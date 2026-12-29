//! Background UDP latency measurements for Discord's advertised RTC regions.

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use futures_util::{StreamExt, stream::FuturesUnordered};
use serde::Deserialize;
use tokio::{
    net::UdpSocket,
    task::JoinHandle,
    time::{Instant, sleep, timeout},
};

const ENDPOINT: &str = "https://latency.discord.media/rtc?v=2";
const FETCH_TIMEOUT: Duration = Duration::from_secs(4);
const PROBE_TIMEOUT: Duration = Duration::from_millis(750);
/// Discord's client fetches the probe addresses 1 to 31 seconds after
/// connecting, then every 6 hours.
const FIRST_FETCH_MS: std::ops::Range<u64> = 1_000..31_000;
const REFETCH: Duration = Duration::from_secs(6 * 60 * 60);
/// It measures again only when its ranking is older than this, or the
/// regions offered changed, or it has none.
const RETEST: Duration = Duration::from_secs(60 * 60);
/// How often it looks whether the route to Discord changed, as when a VPN
/// goes on or off, and then measures at once. Looking sends nothing.
const ROUTE_CHECK: Duration = Duration::from_secs(5);
/// The longest it waits between tries on a new route that doesn't work yet.
const ROUTE_RETRY: Duration = Duration::from_secs(5 * 60);
const MAX_RESPONSE: usize = 16 * 1024;
const MAX_REGIONS: usize = 8;
const SAMPLES: usize = 3;
const REQUEST: u32 = 0x1337_cafe;
const RESPONSE: u32 = 0x1337_f00d;

#[derive(Deserialize)]
struct Region {
    region: String,
    ips: Vec<String>,
}

/// The way to Discord's probe addresses: the address this computer sends to
/// one of them from, which a VPN or another network changes.
#[derive(Clone, Copy)]
struct Route {
    to: SocketAddrV4,
    from: Ipv4Addr,
}

impl Route {
    /// Asks the system for the route it would take now, if it has one.
    fn find(to: SocketAddrV4) -> Option<Self> {
        let socket = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect(to).ok()?;
        match socket.local_addr().ok()?.ip() {
            IpAddr::V4(from) if !from.is_unspecified() => Some(Self { to, from }),
            _ => None,
        }
    }

    /// Whether there is another route now. Being offline isn't one.
    fn changed(self) -> bool {
        Self::find(self.to).is_some_and(|now| now.from != self.from)
    }
}

/// The last measurement, kept for the whole run as Discord's client keeps
/// its `RTCRegionStore`, so a new gateway connection doesn't measure again.
struct Tested {
    at: Option<Instant>,
    /// The regions offered when the ranking was made.
    offered: Vec<String>,
    ranked: Option<Vec<String>>,
    route: Option<Route>,
}

impl Tested {
    const fn nothing() -> Self {
        Self {
            at: None,
            offered: Vec::new(),
            ranked: None,
            route: None,
        }
    }

    /// Whether the ranking was made on another route than `route`.
    fn elsewhere(&self, route: Option<Route>) -> bool {
        matches!((self.route, route), (Some(then), Some(now)) if then.from != now.from)
    }

    fn due(&self, offered: &[String], route: Option<Route>) -> bool {
        self.ranked.is_none()
            || self.offered != offered
            || self.elsewhere(route)
            || self.at.is_none_or(|at| at.elapsed() >= RETEST)
    }

    /// Keeps `ranked`, or if no region answered, the ranking there was,
    /// unless it is another route's.
    fn keep(&mut self, offered: Vec<String>, ranked: Vec<String>, route: Option<Route>) {
        if !ranked.is_empty() {
            self.offered = offered;
            self.ranked = Some(ranked);
        } else if self.elsewhere(route) {
            self.ranked = None;
        }
        self.route = route.or(self.route);
        self.at = Some(Instant::now());
    }
}

static TESTED: Mutex<Tested> = Mutex::new(Tested::nothing());

fn tested() -> MutexGuard<'static, Tested> {
    TESTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Measures in the background while a gateway connection lasts.
pub(crate) struct Ranking {
    task: JoinHandle<()>,
}

impl Ranking {
    /// Measures what Discord offers, or `test_server` in its place.
    pub(crate) fn start(test_server: Option<&str>) -> Self {
        let endpoint =
            test_server.map_or_else(|| ENDPOINT.to_owned(), |server| format!("{server}/rtc?v=2"));
        let task = tokio::spawn(async move {
            let Ok(http) = reqwest::Client::builder()
                .no_proxy()
                // A connection kept from before a VPN went on leads nowhere.
                .pool_max_idle_per_host(0)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(FETCH_TIMEOUT)
                .build()
            else {
                return;
            };
            wait(Duration::from_millis(rand::random_range(FIRST_FETCH_MS))).await;
            let mut retry = ROUTE_CHECK;
            loop {
                refresh(&http, &endpoint).await;
                if route_changed() {
                    // It didn't work out: a VPN may still be connecting.
                    sleep(retry).await;
                    retry = (retry * 2).min(ROUTE_RETRY);
                } else {
                    retry = ROUTE_CHECK;
                    wait(REFETCH).await;
                }
            }
        });
        Self { task }
    }
}

impl Drop for Ranking {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Hands `use_regions` the measured ranking, if there is one yet.
pub(crate) fn with_regions<T>(use_regions: impl FnOnce(Option<&[String]>) -> T) -> T {
    use_regions(tested().ranked.as_deref())
}

/// Whether the ranking was made on a route that is no longer the one.
fn route_changed() -> bool {
    let route = tested().route;
    route.is_some_and(Route::changed)
}

/// Waits for `time`, or less if the route changes.
async fn wait(time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end && !route_changed() {
        sleep(ROUTE_CHECK.min(end - Instant::now())).await;
    }
}

async fn refresh(http: &reqwest::Client, endpoint: &str) {
    let regions = match candidates(http, endpoint).await {
        Ok(regions) => regions,
        Err(error) => {
            tracing::debug!(%error, "could not fetch Discord RTC probe addresses");
            return;
        }
    };
    let offered: Vec<_> = regions.iter().map(|region| region.region.clone()).collect();
    let probe = regions
        .iter()
        .flat_map(|region| &region.ips)
        .find_map(|address| probe_address(address))
        .or_else(|| tested().route.map(|route| route.to));
    let route = probe.and_then(Route::find);
    if !tested().due(&offered, route) {
        return;
    }
    let ranked = measure(regions).await;
    if route.is_some_and(Route::changed) {
        // It changed meanwhile, so these times are of neither route.
        return;
    }
    tested().keep(offered, ranked, route);
}

async fn candidates(http: &reqwest::Client, endpoint: &str) -> anyhow::Result<Vec<Region>> {
    let mut response = http.get(endpoint).send().await?.error_for_status()?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(
            chunk.len() <= MAX_RESPONSE - body.len(),
            "oversized RTC region list"
        );
        body.extend_from_slice(&chunk);
    }
    Ok(serde_json::from_slice(&body)?)
}

async fn measure(regions: Vec<Region>) -> Vec<String> {
    let mut probes = FuturesUnordered::new();
    let mut measured: Vec<_> = regions
        .into_iter()
        .filter(|region| !region.region.is_empty())
        .take(MAX_REGIONS)
        .map(|region| (region.region, region.ips, Vec::new()))
        .collect();
    for (index, (_, addresses, _)) in measured.iter().enumerate() {
        let mut seen = Vec::new();
        for address in addresses
            .iter()
            .filter_map(|address| probe_address(address))
        {
            if seen.contains(&address) {
                continue;
            }
            seen.push(address);
            probes.push(async move { (index, ping(address).await) });
            if seen.len() == SAMPLES {
                break;
            }
        }
    }
    while let Some((index, rtt)) = probes.next().await {
        if let Some(rtt) = rtt {
            measured[index].2.push(rtt);
        }
    }
    let mut ranked: Vec<_> = measured
        .into_iter()
        .filter_map(|(region, _, mut samples)| {
            samples.sort_unstable();
            samples.get(samples.len() / 2).map(|&rtt| (region, rtt))
        })
        .collect();
    ranked.sort_by_key(|(_, rtt)| *rtt);
    tracing::debug!(
        ?ranked,
        "measured UDP round-trip times for Discord voice regions"
    );
    ranked.into_iter().map(|(region, _)| region).collect()
}

fn probe_address(address: &str) -> Option<SocketAddrV4> {
    let address = address.parse::<SocketAddrV4>().ok()?;
    let ip = address.ip();
    let [first, second, _, _] = ip.octets();
    let public = first != 0
        && first < 224
        && !(first == 100 && (64..128).contains(&second))
        && !(first == 198 && matches!(second, 18 | 19))
        && !ip.is_private()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !ip.is_documentation();
    (public && address.port() != 0).then_some(address)
}

async fn ping(address: SocketAddrV4) -> Option<Duration> {
    let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0))
        .await
        .ok()?;
    socket.connect(SocketAddr::V4(address)).await.ok()?;
    let sequence = rand::random::<u32>();
    let mut packet = [0; 8];
    packet[..4].copy_from_slice(&REQUEST.to_be_bytes());
    packet[4..].copy_from_slice(&sequence.to_be_bytes());
    let started = Instant::now();
    socket.send(&packet).await.ok()?;
    packet[..4].copy_from_slice(&RESPONSE.to_be_bytes());
    timeout(PROBE_TIMEOUT, async {
        let mut response = [0; 9];
        loop {
            let size = socket.recv(&mut response).await.ok()?;
            if size == packet.len() && response[..size] == packet {
                return Some(started.elapsed());
            }
        }
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_route_is_due_and_drops_a_ranking_nothing_replaces() {
        let to = "104.29.153.202:19298".parse().unwrap();
        let on = |from: [u8; 4]| {
            Some(Route {
                to,
                from: from.into(),
            })
        };
        let (home, vpn) = (on([192, 168, 1, 20]), on([10, 2, 0, 2]));
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|&name| name.to_owned())
                .collect::<Vec<_>>()
        };
        let offered = names(&["rotterdam", "us-east"]);

        let mut tested = Tested::nothing();
        assert!(tested.due(&offered, home));
        tested.keep(offered.clone(), offered.clone(), home);
        assert!(!tested.due(&offered, home));
        // Offline, there is no route to measure on.
        assert!(!tested.due(&offered, None));
        assert!(tested.due(&offered, vpn));

        // On the same route a failed measurement leaves the ranking.
        tested.keep(offered.clone(), Vec::new(), home);
        assert_eq!(tested.ranked.as_deref(), Some(&*offered));
        tested.keep(offered.clone(), Vec::new(), vpn);
        assert_eq!(tested.ranked, None);
        assert!(!tested.elsewhere(vpn));

        let near = names(&["us-east", "rotterdam"]);
        tested.keep(offered.clone(), near.clone(), vpn);
        assert_eq!(tested.ranked, Some(near));
        assert!(!tested.due(&offered, vpn));
        assert!(tested.due(&offered, home));
    }

    #[test]
    fn a_route_changes_with_the_address_sent_from() {
        let to = "127.0.0.1:50000".parse().unwrap();
        let route = Route::find(to).unwrap();
        assert_eq!(route.from, Ipv4Addr::LOCALHOST);
        assert!(!route.changed());
        let from = Ipv4Addr::new(10, 2, 0, 2);
        assert!(Route { to, from }.changed());
    }

    #[tokio::test]
    async fn latency_probe_checks_the_response_magic_and_sequence() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let SocketAddr::V4(address) = server.local_addr().unwrap() else {
            unreachable!()
        };
        let (rtt, ()) = tokio::join!(ping(address), async {
            let mut packet = [0; 8];
            let (size, source) = server.recv_from(&mut packet).await.unwrap();
            assert_eq!(size, packet.len());
            assert_eq!(packet[..4], REQUEST.to_be_bytes());
            // Matching the sequence alone is insufficient.
            server.send_to(&packet, source).await.unwrap();
            packet[..4].copy_from_slice(&RESPONSE.to_be_bytes());
            packet[7] ^= 1;
            server.send_to(&packet, source).await.unwrap();
            packet[7] ^= 1;
            server.send_to(&packet, source).await.unwrap();
        });
        assert!(rtt.is_some());
        assert!(probe_address("127.0.0.1:50000").is_none());
    }
}
