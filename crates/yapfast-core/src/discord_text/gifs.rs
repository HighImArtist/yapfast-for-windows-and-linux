//! The GIF picker's commands: trending terms, searches, suggestions, the
//! account's favourites, and the pictures the picker shows.

use super::*;
use crate::chat::{FavoriteGif, Gif, GifCategory, PassingFile};
use tokio::sync::{Semaphore, SemaphorePermit, watch};

/// The largest GIF picture the picker downloads. A favourite from another
/// client may be a full-size `.gif`.
const MAX_GIF_BYTES: usize = 8 * 1024 * 1024;
/// How many of the picker's pictures download at once, GIFs and stickers
/// together. It bounds the buffers held, and what a fast scroll starts.
static DOWNLOAD_TURNS: Semaphore = Semaphore::const_new(12);
/// How many of them decode at once. Those on disk wait for these alone, so a
/// download never holds them up.
static DECODE_TURNS: Semaphore = Semaphore::const_new(4);

/// A tile can leave while waiting for a download, a decode or a thumbnail
/// encoder. Cancellation wins even if a slot has just opened.
async fn turn<'a>(
    slots: &'a Semaphore,
    cancelled: &mut watch::Receiver<bool>,
) -> Option<SemaphorePermit<'a>> {
    tokio::select! {
        biased;
        _ = cancelled.wait_for(|cancelled| *cancelled) => None,
        permit = slots.acquire() => permit.ok(),
    }
}

/// Carries out a GIF picker command, or gives back any other.
pub(super) fn command(
    command: Command,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) -> Option<Command> {
    let Command::Discord(command) = command else {
        return Some(command);
    };
    let discord = match (&command, discord) {
        (
            DiscordCommand::GifCategories
            | DiscordCommand::Gifs(_)
            | DiscordCommand::GifSuggestions(_)
            | DiscordCommand::GifPicked { .. }
            | DiscordCommand::FavoriteGifs
            | DiscordCommand::SetFavoriteGifs(_)
            | DiscordCommand::SetFavoriteEmojis(_)
            | DiscordCommand::SetFavoriteStickers(_)
            | DiscordCommand::GifPicture { .. }
            | DiscordCommand::PrefetchFavorites(_),
            Ok(discord),
        ) => discord.clone(),
        (DiscordCommand::GifCategories, Err(why)) => {
            let _ = events.send(Event::GifCategories(Err(why.into())));
            return None;
        }
        (DiscordCommand::Gifs(query), Err(why)) => {
            let _ = events.send(Event::Gifs {
                query: query.clone(),
                result: Err(why.into()),
            });
            return None;
        }
        (DiscordCommand::FavoriteGifs, Err(why)) => {
            let _ = events.send(Event::FavoriteGifs(Err(why.into())));
            return None;
        }
        (
            DiscordCommand::GifSuggestions(_)
            | DiscordCommand::GifPicked { .. }
            | DiscordCommand::SetFavoriteGifs(_)
            | DiscordCommand::SetFavoriteEmojis(_)
            | DiscordCommand::SetFavoriteStickers(_)
            | DiscordCommand::GifPicture { .. }
            | DiscordCommand::PrefetchFavorites(_),
            Err(_),
        ) => return None,
        _ => return Some(Command::Discord(command)),
    };
    let events = events.clone();
    match command {
        DiscordCommand::GifCategories => {
            tokio::spawn(async move {
                // The home Discord last answered shows at once, and one answered
                // within a day is shown without asking again: its terms are
                // trending ones, which move daily.
                let kept = tokio::task::spawn_blocking(yapfast_discord::cache::gif_home_answer)
                    .await
                    .ok()
                    .flatten();
                if let Some(home) = &kept {
                    let (categories, preview) = kept_home(home);
                    let _ = events.send(Event::GifCategories(Ok((categories, preview))));
                    if yapfast_discord::cache::gif_home_is_fresh(home.fetched) {
                        let urls = home.terms.iter().map(|term| term.src.clone()).collect();
                        keep_home_pictures(&discord, urls).await;
                        return;
                    }
                }
                match discord.gifs_trending().await {
                    Ok(trending) => {
                        let categories = trending
                            .categories
                            .iter()
                            .map(|category| GifCategory {
                                name: category.name.clone(),
                                src: category.src.clone(),
                            })
                            .collect();
                        let home = yapfast_discord::cache::KeptHome {
                            fetched: now_ms(),
                            terms: trending
                                .categories
                                .iter()
                                .map(|category| yapfast_discord::cache::KeptTerm {
                                    name: category.name.clone(),
                                    src: category.src.clone(),
                                })
                                .collect(),
                            preview: trending.preview.as_ref().map(kept_gif),
                        };
                        let _ = tokio::task::spawn_blocking(move || {
                            yapfast_discord::cache::keep_gif_home_answer(&home);
                        })
                        .await;
                        let preview = trending.preview.map(gif);
                        let _ = events.send(Event::GifCategories(Ok((categories, preview))));
                        let urls = trending
                            .categories
                            .into_iter()
                            .map(|category| category.src)
                            .collect();
                        keep_home_pictures(&discord, urls).await;
                    }
                    // A kept home still shows when Discord can't be asked.
                    Err(error) if kept.is_some() => {
                        tracing::debug!(failure = ?yapfast_discord::api::request_failure(&error), "could not refresh the GIF picker's home");
                    }
                    Err(error) => {
                        let _ = events.send(Event::GifCategories(Err(format!(
                            "Couldn't load GIFs: {error}"
                        ))));
                    }
                }
            });
        }
        DiscordCommand::Gifs(query) => {
            tokio::spawn(async move {
                let found = match &query {
                    Some(query) => discord.gifs_search(query).await,
                    None => discord.gifs_trending_gifs().await,
                };
                let result = found
                    .map(|gifs| gifs.into_iter().map(gif).collect())
                    .map_err(|error| format!("Couldn't load GIFs: {error}"));
                let _ = events.send(Event::Gifs { query, result });
            });
        }
        DiscordCommand::GifSuggestions(query) => {
            tokio::spawn(async move {
                // As Discord's client asks: five, which show under the results.
                match discord.gifs_suggest(&query, 5).await {
                    Ok(terms) => {
                        let _ = events.send(Event::GifSuggestions { query, terms });
                    }
                    Err(error) => {
                        tracing::debug!(failure = ?yapfast_discord::api::request_failure(&error), "could not suggest GIF searches");
                    }
                }
            });
        }
        DiscordCommand::GifPicked { id, query } => {
            tokio::spawn(async move {
                if let Err(error) = discord.gif_select(&id, &query).await {
                    tracing::debug!(failure = ?yapfast_discord::api::request_failure(&error), "could not report the GIF picked");
                }
            });
        }
        DiscordCommand::FavoriteGifs => {
            tokio::spawn(async move {
                if let Some(kept) = discord.kept_favorite_gifs().await {
                    let kept = kept.into_iter().map(favorite).collect();
                    let _ = events.send(Event::KeptFavoriteGifs(kept));
                }
                let result = match discord.favorite_gifs_and_emojis().await {
                    Ok((favorites, emojis)) => {
                        let _ = events.send(Event::DiscordEmojis(super::account::emojis(emojis)));
                        Ok(favorites.into_iter().map(favorite).collect())
                    }
                    Err(error) => Err(format!("Couldn't load your favourite GIFs: {error}")),
                };
                let _ = events.send(Event::FavoriteGifs(result));
            });
        }
        DiscordCommand::SetFavoriteGifs(favorites) => {
            tokio::spawn(async move {
                let kept: Vec<yapfast_discord::gifs::Favorite> = favorites
                    .into_iter()
                    .map(|favorite| yapfast_discord::gifs::Favorite {
                        url: favorite.url,
                        src: favorite.src,
                        video: favorite.video,
                        width: favorite.width,
                        height: favorite.height,
                        order: favorite.order,
                    })
                    .collect();
                if let Err(error) = discord.set_favorite_gifs(&kept).await {
                    let _ = events.send(Event::Error(format!(
                        "Couldn't save your favourite GIFs: {error}"
                    )));
                }
            });
        }
        DiscordCommand::SetFavoriteStickers(favorites) => {
            tokio::spawn(async move {
                if let Err(error) = discord.set_favorite_stickers(&favorites).await {
                    let _ = events.send(Event::Error(format!(
                        "Couldn't save your favourite stickers: {error}"
                    )));
                }
            });
        }
        DiscordCommand::SetFavoriteEmojis(favorites) => {
            tokio::spawn(async move {
                if let Err(error) = discord.set_favorite_emojis(&favorites).await {
                    let _ = events.send(Event::Error(format!(
                        "Couldn't save your favourite emoji: {error}"
                    )));
                }
            });
        }
        DiscordCommand::PrefetchFavorites(urls) => {
            tokio::spawn(async move {
                // The favourites are exactly these, so the cache lets the others go.
                let Ok((urls, room)) = tokio::task::spawn_blocking(move || {
                    yapfast_discord::cache::retain_gif_thumbnails(&urls);
                    (urls, yapfast_discord::cache::gif_room())
                })
                .await
                else {
                    return;
                };
                let favorites = urls.len();
                let tenor = urls
                    .iter()
                    .filter(|url| yapfast_discord::gifs::small_video(url).is_some())
                    .count();
                let ahead = Arc::new(std::sync::Mutex::new(FetchedAhead::default()));
                let turns = Arc::new(tokio::sync::Semaphore::new(FETCHES_AHEAD));
                for url in urls {
                    let Ok(turn) = turns.clone().acquire_owned().await else {
                        return;
                    };
                    // Discord's files have no limit to keep to until one answers
                    // 429, and then the rest can wait for the next start.
                    let (bytes, limited) = {
                        let ahead = ahead
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        (ahead.bytes, ahead.rate_limited > 0)
                    };
                    if bytes >= room || limited {
                        break;
                    }
                    let discord = discord.clone();
                    let ahead = ahead.clone();
                    tokio::spawn(async move {
                        let _turn = turn;
                        let fetched = fetch_favorite_ahead(&discord, &url).await;
                        ahead
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .count(fetched);
                    });
                }
                // Every turn back means every download ended.
                let _ = turns.acquire_many(FETCHES_AHEAD as u32).await;
                let ahead = ahead
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                tracing::info!(
                    favorites,
                    tenor,
                    already_kept = ahead.already_kept,
                    skipped = ahead.skipped,
                    fetched = ahead.fetched,
                    megabytes = ahead.bytes / 1_000_000,
                    left_for_tiles = ahead.left_for_tiles,
                    gone = ahead.gone,
                    failed = ahead.failed,
                    rate_limited = ahead.rate_limited,
                    "fetched favourite GIFs ahead"
                );
            });
        }
        DiscordCommand::GifPicture {
            url,
            width,
            height,
            favorite,
            mut cancelled,
        } => {
            tokio::spawn(async move {
                let size = (width, height);
                let picture = if favorite {
                    favorite_picture(&discord, &url, size, &mut cancelled).await
                } else {
                    picture(&discord, &url, size, &mut cancelled).await
                };
                if *cancelled.borrow() {
                    return;
                }
                let _ = events.send(Event::GifPicture {
                    url,
                    picture: picture.map(Arc::new),
                });
            });
        }
        _ => {}
    }
    None
}

/// The GIF picture at `url`, fit to `width` by `height`.
async fn picture(
    discord: &Discord,
    url: &str,
    (width, height): (u32, u32),
    cancelled: &mut watch::Receiver<bool>,
) -> Option<Picture> {
    // The home's pictures are fetched ahead into the home's cache, and its tiles
    // read them from there.
    let home = url.to_owned();
    let find = move || {
        yapfast_discord::cache::kept_gif_home(&home)
            .map(|kept| crate::chat::decode_picture_at(&kept, width, height))
    };
    if let Some(picture) = decoded(find, cancelled).await? {
        return picture;
    }
    fetched(discord, url, MAX_GIF_BYTES, cancelled, move |data| {
        crate::chat::decode_picture(data, width, height)
    })
    .await
}

/// What `decode` makes in its turn, off the async threads. `None` once the
/// tile left.
async fn decoded<T: Send + 'static>(
    decode: impl FnOnce() -> T + Send + 'static,
    cancelled: &mut watch::Receiver<bool>,
) -> Option<T> {
    let _turn = turn(&DECODE_TURNS, cancelled).await?;
    let cancelled = cancelled.clone();
    // The turn is kept until the decode ends, also when the tile left.
    tokio::task::spawn_blocking(move || (!*cancelled.borrow()).then(decode))
        .await
        .ok()?
}

/// The picker's picture at `url` as `decode` makes it of its file, kept on
/// disk or downloaded, which takes at most `limit` bytes.
pub(super) async fn fetched(
    discord: &Discord,
    url: &str,
    limit: usize,
    cancelled: &mut watch::Receiver<bool>,
    decode: impl FnOnce(&[u8]) -> Option<Picture> + Send + 'static,
) -> Option<Picture> {
    let known = url.to_owned();
    let kept = tokio::task::spawn_blocking(move || yapfast_discord::cache::picture_is_kept(&known))
        .await
        .ok()?;
    if *cancelled.borrow() {
        return None;
    }
    // Kept until the decode ends, so no more than its turns' files are held.
    // A download already started finishes when its tile leaves: the cache
    // has it then, and a fast scroll doesn't open a connection for each tile
    // that passes.
    let _turn = match kept {
        true => None,
        false => Some(turn(&DOWNLOAD_TURNS, cancelled).await?),
    };
    match discord.download_now(url, limit).await {
        Ok(data) => decoded(move || decode(&data), cancelled).await?,
        Err(error) => {
            tracing::debug!(failure = ?yapfast_discord::api::request_failure(&error), "could not download a picture for the picker");
            None
        }
    }
}

/// A favourite GIF's picture, from the thumbnail kept of it, or else from its
/// download, which is kept or has a thumbnail made of it once it shows; its
/// frames read from the file as they show.
async fn favorite_picture(
    discord: &Discord,
    url: &str,
    (width, height): (u32, u32),
    cancelled: &mut watch::Receiver<bool>,
) -> Option<Picture> {
    let lookup = url.to_owned();
    let find = move || {
        yapfast_discord::cache::kept_gif(&lookup)
            .map(|path| crate::chat::decode_picture_at(&path, width, height))
    };
    if let Some(picture) = decoded(find, cancelled).await? {
        return picture;
    }
    let turn = turn(&DOWNLOAD_TURNS, cancelled).await?;
    let download = download_gif(discord, favorite_sources(url, MAX_FAVORITE_BYTES), url)
        .await
        .ok()?;
    drop(turn);
    // Kept also when the tile left meanwhile.
    let favorite = url.to_owned();
    let (kept, download) =
        tokio::task::spawn_blocking(move || (keep_as_is(&favorite, &download), download.file))
            .await
            .ok()?;
    if let Some(kept) = kept {
        let decode = move || crate::chat::decode_picture_at(&kept, width, height);
        return decoded(decode, cancelled).await?;
    }
    let shown = download.clone();
    let decode = move || crate::chat::decode_passing(&shown, width, height);
    let picture = decoded(decode, cancelled).await?;
    let (url, mut cancelled) = (url.to_owned(), cancelled.clone());
    tokio::spawn(async move { make_thumbnail(&url, download, width, &mut cancelled).await });
    picture
}

/// The most a favourite's picture downloads to make its thumbnail from:
/// Tenor's full-size GIFs took up to 24 MB.
const MAX_FAVORITE_BYTES: u64 = 40 * 1024 * 1024;
/// A favourite's picture this small, or a video, is its own thumbnail. A
/// small GIF keeps its transparency, which VP9 can't.
const KEPT_AS_IS: u64 = 256 * 1024;
/// A picture no thumbnail could be made of is kept if it's no larger, and a
/// start fetches a favourite's video ahead if it's no larger.
const KEPT_UNMADE: u64 = 8 * 1024 * 1024;
/// How wide a picture Discord's media proxy is asked for as a favourite's
/// thumbnail: a tile's width in the picker as it opens.
const SIZED_WIDTH: u32 = 240;
/// The most such a picture takes. At the median it took 205 KB of GIFs of
/// 1.5 MB, and at most 1.2 MB of one of 5.8 MB.
const MAX_SIZED_BYTES: u64 = 3 * 1024 * 1024;

/// Why [`download_gif`] has no file to give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NoDownload {
    TooLarge,
    RateLimited,
    Gone,
    Failed,
}

impl NoDownload {
    fn of(error: &anyhow::Error) -> Self {
        use yapfast_discord::api::{Refused, TooLarge};
        let refused = error.downcast_ref::<Refused>();
        if error.is::<TooLarge>() {
            Self::TooLarge
        } else if refused.is_some_and(Refused::rate_limited) {
            Self::RateLimited
        } else if refused.is_some_and(Refused::gone) {
            Self::Gone
        } else {
            Self::Failed
        }
    }
}

/// An address a GIF may be downloaded from.
struct Source {
    url: String,
    limit: u64,
    /// Its file is small enough to be the thumbnail.
    small: bool,
}

/// Where the favourite whose picture is at `url` may be downloaded from,
/// smallest first: Tenor's small MP4, Discord's proxy of it as small as a
/// tile, and the picture itself, up to `limit`.
fn favorite_sources(url: &str, limit: u64) -> Vec<Source> {
    use yapfast_discord::gifs::{sized, small_video};
    let small = |url, limit| Source {
        url,
        limit,
        small: true,
    };
    let video = small_video(url).map(|video| small(video, KEPT_UNMADE));
    let sized = sized(url, SIZED_WIDTH).map(|sized| small(sized, MAX_SIZED_BYTES));
    let itself = Source {
        url: url.to_owned(),
        limit,
        small: false,
    };
    video.into_iter().chain(sized).chain([itself]).collect()
}

/// A GIF's file as it was downloaded, which goes unless it's kept.
struct Download {
    file: Arc<PassingFile>,
    small: bool,
}

/// Downloads the GIF whose picture is at `url` to a new file from the first
/// of `sources` that has it. A host answering 429 isn't asked for the rest.
async fn download_gif(
    discord: &Discord,
    sources: Vec<Source>,
    url: &str,
) -> Result<Download, NoDownload> {
    use std::io::Seek;
    let target = url.to_owned();
    let (download, mut file) =
        tokio::task::spawn_blocking(move || yapfast_discord::cache::gif_download(&target))
            .await
            .ok()
            .flatten()
            .ok_or(NoDownload::Failed)?;
    let download = PassingFile::new(download);
    let mut end = NoDownload::Failed;
    for source in sources {
        if file.set_len(0).and_then(|()| file.rewind()).is_err() {
            break;
        }
        match discord
            .download_into(&source.url, &mut file, source.limit)
            .await
        {
            Ok(_) => {
                return Ok(Download {
                    file: download,
                    small: source.small,
                });
            }
            Err(error) => {
                end = NoDownload::of(&error);
                if end == NoDownload::RateLimited {
                    break;
                }
            }
        }
    }
    drop(file);
    tracing::debug!(failure = ?end, "GIF download failed");
    Err(end)
}

/// At most two favourite thumbnails are encoded at once, so opening the picker
/// doesn't saturate every CPU core.
static THUMBNAIL_TURNS: Semaphore = Semaphore::const_new(2);

/// Makes the thumbnail of the favourite whose picture is at `url`, for tiles
/// `width` wide, from what [`download_gif`] downloaded.
async fn make_thumbnail(
    url: &str,
    download: Arc<PassingFile>,
    width: u32,
    cancelled: &mut watch::Receiver<bool>,
) -> Option<PathBuf> {
    let _turn = turn(&THUMBNAIL_TURNS, cancelled).await?;
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || thumbnail(&url, download.path(), width))
        .await
        .ok()?
}

/// How many favourites a start fetches ahead at once.
const FETCHES_AHEAD: usize = 8;

/// What one favourite's fetching ahead came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ahead {
    AlreadyKept,
    /// An earlier start found it too large, or gone.
    Skipped,
    /// Kept, at this many bytes.
    Fetched(u64),
    /// Larger than is cheap to keep: a tile makes its thumbnail.
    LeftForTile,
    Gone,
    RateLimited,
    Failed,
}

/// What a start's fetching ahead came to, which the log reports.
#[derive(Default)]
struct FetchedAhead {
    already_kept: usize,
    skipped: usize,
    fetched: usize,
    bytes: u64,
    left_for_tiles: usize,
    gone: usize,
    rate_limited: usize,
    failed: usize,
}

impl FetchedAhead {
    fn count(&mut self, ahead: Ahead) {
        match ahead {
            Ahead::AlreadyKept => self.already_kept += 1,
            Ahead::Skipped => self.skipped += 1,
            Ahead::Fetched(size) => {
                self.fetched += 1;
                self.bytes += size;
            }
            Ahead::LeftForTile => self.left_for_tiles += 1,
            Ahead::Gone => self.gone += 1,
            Ahead::RateLimited => self.rate_limited += 1,
            Ahead::Failed => self.failed += 1,
        }
    }
}

/// Keeps the favourite whose picture is at `url` if that's cheap. A picture
/// Discord's proxy doesn't make smaller, and that isn't a video, gives up as soon
/// as it passes [`KEPT_AS_IS`], for a tile to make its thumbnail when it first
/// shows, since encoding every favourite at a start would cost far more than
/// waiting. One too large or gone isn't asked for again at a start.
async fn fetch_favorite_ahead(discord: &Discord, url: &str) -> Ahead {
    use yapfast_discord::cache::{gif_ahead_skipped, has_gif, skip_gif_ahead};
    let known = url.to_owned();
    let found = tokio::task::spawn_blocking(move || {
        if has_gif(&known) {
            Some(Ahead::AlreadyKept)
        } else {
            gif_ahead_skipped(&known).then_some(Ahead::Skipped)
        }
    })
    .await;
    if let Ok(Some(found)) = found {
        return found;
    }
    let limit = if yapfast_discord::gifs::names_video(url) {
        KEPT_UNMADE
    } else {
        KEPT_AS_IS
    };
    let download = match download_gif(discord, favorite_sources(url, limit), url).await {
        Ok(download) => download,
        Err(NoDownload::TooLarge) => {
            skip_gif_ahead(url);
            return Ahead::LeftForTile;
        }
        Err(NoDownload::Gone) => {
            skip_gif_ahead(url);
            return Ahead::Gone;
        }
        Err(NoDownload::RateLimited) => return Ahead::RateLimited,
        Err(NoDownload::Failed) => return Ahead::Failed,
    };
    let url = url.to_owned();
    tokio::task::spawn_blocking(
        move || match keep_as_is(&url, &download).map(std::fs::metadata) {
            Some(Ok(kept)) => Ahead::Fetched(kept.len()),
            Some(Err(_)) => Ahead::Failed,
            None => {
                skip_gif_ahead(&url);
                Ahead::LeftForTile
            }
        },
    )
    .await
    .unwrap_or(Ahead::Failed)
}

/// Keeps what was downloaded of the favourite whose picture is at `url` as its
/// thumbnail, if it needs none made of it.
fn keep_as_is(url: &str, download: &Download) -> Option<PathBuf> {
    use yapfast_discord::cache::{KeptGif, keep_gif};
    let file = download.file.path();
    let size = std::fs::metadata(file).ok()?.len();
    (download.small || is_own_thumbnail(file, size))
        .then(|| keep_gif(url, KeptGif::File(file)))
        .flatten()
}

/// Whether the picture in `file`, `size` bytes, needs no thumbnail made of it.
fn is_own_thumbnail(file: &std::path::Path, size: u64) -> bool {
    let mut start = [0; 8];
    size <= KEPT_AS_IS
        || std::fs::File::open(file)
            .and_then(|mut opened| std::io::Read::read_exact(&mut opened, &mut start))
            .is_ok_and(|()| crate::video::is_video(&start))
}

/// Keeps the home's pictures at `urls`, each trending term's first GIF, so its
/// tiles animate from the disk, and lets go of those it no longer offers.
async fn keep_home_pictures(discord: &Discord, mut urls: Vec<String>) {
    urls.retain(|url| !url.is_empty());
    urls.sort_unstable();
    urls.dedup();
    let Ok(urls) = tokio::task::spawn_blocking(move || {
        yapfast_discord::cache::retain_gif_home(&urls);
        urls
    })
    .await
    else {
        return;
    };
    let turns = Arc::new(tokio::sync::Semaphore::new(8));
    for url in urls {
        let Ok(turn) = turns.clone().acquire_owned().await else {
            return;
        };
        let discord = discord.clone();
        tokio::spawn(async move {
            let _turn = turn;
            keep_home_picture(&discord, &url).await;
        });
    }
}

/// The home Discord last answered, as the picker shows it.
fn kept_home(home: &yapfast_discord::cache::KeptHome) -> (Vec<GifCategory>, Option<Gif>) {
    let categories = home
        .terms
        .iter()
        .map(|term| GifCategory {
            name: term.name.clone(),
            src: term.src.clone(),
        })
        .collect();
    let preview = home.preview.as_ref().map(|kept| Gif {
        id: kept.id.clone(),
        url: kept.url.clone(),
        src: kept.src.clone(),
        gif_src: kept.gif_src.clone(),
        width: kept.width,
        height: kept.height,
    });
    (categories, preview)
}

/// One of the home's GIFs as it is kept.
fn kept_gif(gif: &yapfast_discord::gifs::Gif) -> yapfast_discord::cache::KeptHomeGif {
    yapfast_discord::cache::KeptHomeGif {
        id: gif.id.clone(),
        url: gif.url.clone(),
        src: gif.src.clone(),
        gif_src: gif.gif_src.clone(),
        width: gif.width,
        height: gif.height,
    }
}

/// The time now, in Unix milliseconds.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|since| since.as_millis() as u64)
        .unwrap_or_default()
}

/// Keeps the home's picture at `url` in the home's own cache, unless it's there
/// already.
async fn keep_home_picture(discord: &Discord, url: &str) -> Option<()> {
    let known = url.to_owned();
    let kept = tokio::task::spawn_blocking(move || yapfast_discord::cache::kept_gif_home(&known))
        .await
        .ok()?;
    if kept.is_some() {
        return None;
    }
    let source = |url, small| Source {
        url,
        limit: MAX_GIF_BYTES as u64,
        small,
    };
    let video = yapfast_discord::gifs::small_video(url).map(|video| source(video, true));
    let sources = video.into_iter().chain([source(url.to_owned(), false)]);
    let download = download_gif(discord, sources.collect(), url).await.ok()?;
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || {
        yapfast_discord::cache::keep_gif_home(&url, download.file.path()).map(|_| ())
    })
    .await
    .ok()?
}

/// Keeps a VP9 WebM of the picture downloaded to `download`, at `width`, as the
/// favourite's thumbnail, or the picture itself when none can be made of it.
fn thumbnail(url: &str, download: &std::path::Path, width: u32) -> Option<PathBuf> {
    use yapfast_discord::cache::{KeptGif, keep_gif};
    let size = std::fs::metadata(download).ok()?.len();
    let made = crate::chat::decode_picture_at(download, width, width.saturating_mul(4))
        .and_then(|picture| crate::clip::thumbnail(&picture));
    match made {
        Some(webm) => keep_gif(url, KeptGif::Bytes(&webm)),
        // A tile may still be showing the download.
        None if size <= KEPT_UNMADE => {
            keep_gif(url, KeptGif::Bytes(&std::fs::read(download).ok()?))
        }
        None => None,
    }
}

/// A message's picture as a GIF to keep among the favourites, as Discord's
/// client offers it on any picture that moves: by the address it was linked
/// by, a GIF's page or the picture's own, or an attached file's address.
pub(crate) fn favorite_gif(attachment: &yapfast_discord::message::Attachment) -> Option<Gif> {
    // Messages kept before Yapfast knew what moves have the name to go by.
    let moves = attachment.animated
        || attachment.link_url.is_some()
        || attachment.name.to_lowercase().ends_with(".gif");
    if !attachment.image || !moves {
        return None;
    }
    let (width, height) = attachment.dimensions.unwrap_or_default();
    let url = attachment.link_url.as_deref().unwrap_or(&attachment.url);
    Some(Gif {
        id: None,
        url: favorite_key(url),
        src: favorite_key(&attachment.url),
        gif_src: String::new(),
        width,
        height,
    })
}

/// `url` as Discord's client keys a favourite by: an attached file's address
/// on Discord's CDN or media proxy without `ex`, `is` and `hm`, which sign it
/// for a while, and any other address as it is.
fn favorite_key(url: &str) -> String {
    let attached = url
        .split_once("://")
        .and_then(|(_, rest)| rest.split_once('/'))
        .is_some_and(|(host, path)| {
            ["cdn.discordapp.com", "media.discordapp.net"]
                .iter()
                .any(|known| discord_host(host, known))
                && ["attachments/", "ephemeral-attachments/"]
                    .iter()
                    .any(|kept| path.starts_with(kept))
        });
    let Some((path, query)) = url.split_once('?').filter(|_| attached) else {
        return url.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| !matches!(pair.split('=').next(), Some("" | "ex" | "is" | "hm")))
        .collect();
    if kept.is_empty() {
        path.to_owned()
    } else {
        format!("{path}?{}", kept.join("&"))
    }
}

/// Whether `host` is `known` as Discord's client matches it: itself, a name
/// under it, or a numbered sibling such as `cdn-2.discordapp.com`.
fn discord_host(host: &str, known: &str) -> bool {
    if host == known
        || host
            .strip_suffix(known)
            .is_some_and(|start| start.ends_with('.'))
    {
        return true;
    }
    let (Some((label, domain)), Some((known_label, known_domain))) =
        (host.split_once('.'), known.split_once('.'))
    else {
        return false;
    };
    domain == known_domain
        && label
            .strip_prefix(known_label)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|rest| !rest.is_empty())
}

/// The favourites another client changed, as Yapfast shows them.
pub(super) fn favorites(favorites: &[yapfast_discord::gifs::Favorite]) -> Vec<FavoriteGif> {
    favorites.iter().cloned().map(favorite).collect()
}

fn gif(gif: yapfast_discord::gifs::Gif) -> Gif {
    Gif {
        id: gif.id,
        url: gif.url,
        src: gif.src,
        gif_src: gif.gif_src,
        width: gif.width,
        height: gif.height,
    }
}

fn favorite(favorite: yapfast_discord::gifs::Favorite) -> FavoriteGif {
    FavoriteGif {
        url: favorite.url,
        src: favorite.src,
        video: favorite.video,
        width: favorite.width,
        height: favorite.height,
        order: favorite.order,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_cancelled_favourite_discards_its_download_before_encoding() {
        let folder = tempfile::tempdir().unwrap();
        let download = folder.path().join("tile.download");
        std::fs::write(&download, noisy_gif(2)).unwrap();
        let (cancel, mut cancelled) = watch::channel(false);
        let busy = THUMBNAIL_TURNS.acquire_many(2).await.unwrap();
        let passing = PassingFile::new(download.clone());
        let mut make = Box::pin(make_thumbnail("cancelled", passing, 32, &mut cancelled));
        assert!(futures_util::poll!(&mut make).is_pending());
        cancel.send_replace(true);
        assert!(
            tokio::time::timeout(std::time::Duration::from_secs(5), make)
                .await
                .expect("cancellation does not wait for an encoder")
                .is_none()
        );
        assert!(!download.exists());
        drop(busy);
    }

    #[tokio::test]
    async fn what_is_on_disk_waits_for_no_download() {
        let (_cancel, mut cancelled) = watch::channel(false);
        let _downloads = DOWNLOAD_TURNS.acquire_many(12).await.unwrap();
        let _encoders = THUMBNAIL_TURNS.acquire_many(2).await.unwrap();
        let read = decoded(|| "kept", &mut cancelled);
        let read = tokio::time::timeout(std::time::Duration::from_secs(5), read).await;
        assert_eq!(read.expect("a turn of its own"), Some("kept"));
    }

    #[tokio::test]
    async fn a_tile_that_left_decodes_nothing() {
        let (cancel, mut cancelled) = watch::channel(false);
        cancel.send_replace(true);
        assert_eq!(decoded(|| "kept", &mut cancelled).await, None);
    }

    #[test]
    fn a_large_download_shows_until_its_tile_leaves() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("large.download");
        std::fs::write(&path, noisy_gif(5)).unwrap();
        let file = PassingFile::new(path.clone());
        let picture = crate::chat::decode_passing(&file, 32, 128).unwrap();
        drop(file);
        assert_eq!(picture.frames().count(), 5, "it moves from the download");
        drop(picture);
        assert!(!path.exists(), "and the download goes with it");
    }

    #[test]
    fn asks_for_the_smallest_file_first() {
        let from = |url: &str| {
            favorite_sources(url, 9)
                .into_iter()
                .map(|source| (source.url, source.limit, source.small))
                .collect::<Vec<_>>()
        };
        let tenor = "https://media.tenor.com/abcAAAAC/wave.gif";
        assert_eq!(
            from(tenor),
            [
                (
                    "https://media.tenor.com/abcAAAP1/wave.mp4".to_owned(),
                    KEPT_UNMADE,
                    true
                ),
                (tenor.to_owned(), 9, false)
            ]
        );
        let proxied = "https://images-ext-1.discordapp.net/external/a/https/example.com/b.gif";
        let found = from(proxied);
        assert!(found[0].0.contains("width=240&format=webp&animated=true") && found[0].2);
        assert_eq!(found[1], (proxied.to_owned(), 9, false));
        let video = "https://images-ext-1.discordapp.net/external/a/https/media.tenor.com/b/c.mp4";
        assert_eq!(from(video), [(video.to_owned(), 9, false)]);
    }

    /// A GIF of noise, which compresses badly, so `frames` frames make a
    /// large file.
    fn noisy_gif(frames: u32) -> Vec<u8> {
        let mut seed = 7u32;
        let mut data = Vec::new();
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut data);
            for _ in 0..frames {
                let picture = image::RgbaImage::from_fn(64, 48, |_, _| {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let [r, g, b, _] = seed.to_le_bytes();
                    image::Rgba([r, g, b, 255])
                });
                encoder
                    .encode_frame(image::Frame::from_parts(
                        picture,
                        0,
                        0,
                        image::Delay::from_numer_denom_ms(80, 1),
                    ))
                    .unwrap();
            }
        }
        data
    }

    #[test]
    fn stars_moving_pictures_by_the_address_discords_client_keeps_them_by() {
        // A favourite saved under a direct link to the file, sent from the
        // favourites: Discord unfurls it into an image embed of the link.
        let link = "https://static.klipy.com/ii/wave.webp";
        let message = yapfast_discord::message::parse(&serde_json::json!({
            "id": "1", "channel_id": "2", "content": link,
            "author": {"id": "3", "username": "alice"},
            "timestamp": "2026-10-15T10:00:00+00:00",
            "attachments": [
                {"id": "4", "filename": "spin.webp", "size": 1000, "width": 220, "height": 220,
                 "url": "https://cdn.discordapp.com/attachments/2/4/spin.webp?ex=1&is=2&hm=3&",
                 "proxy_url": "https://media.discordapp.net/attachments/2/4/spin.webp?ex=1&is=2&hm=3&",
                 "content_type": "image/webp", "flags": 32},
                {"id": "5", "filename": "still.png", "size": 1000, "width": 64, "height": 64,
                 "url": "https://cdn.discordapp.com/attachments/2/5/still.png",
                 "proxy_url": "https://media.discordapp.net/attachments/2/5/still.png",
                 "content_type": "image/png"},
            ],
            "embeds": [{
                "type": "image", "url": link,
                "thumbnail": {
                    "url": link,
                    "proxy_url": "https://images-ext-1.discordapp.net/external/x/https/static.klipy.com/ii/wave.webp",
                    "width": 220, "height": 165, "content_type": "image/webp",
                    "placeholder": "", "placeholder_version": 1, "flags": 32,
                },
            }],
        }))
        .unwrap();
        let stars: Vec<_> = message
            .attachments
            .iter()
            .map(|attachment| favorite_gif(attachment).map(|gif| gif.url))
            .collect();
        assert_eq!(
            stars,
            [
                // An animated WebP, by its address without the signature.
                Some("https://cdn.discordapp.com/attachments/2/4/spin.webp".to_owned()),
                // A still picture has no star.
                None,
                Some(link.to_owned()),
            ]
        );
        let linked = favorite_gif(&message.attachments[2]).unwrap();
        assert!(
            linked
                .src
                .starts_with("https://images-ext-1.discordapp.net/external/")
        );
        assert_eq!((linked.width, linked.height), (220, 165));

        // Only Discord's own files lose their query.
        assert_eq!(
            favorite_key(
                "https://media.discordapp.net/ephemeral-attachments/1/2/a.gif?ex=1&width=40"
            ),
            "https://media.discordapp.net/ephemeral-attachments/1/2/a.gif?width=40"
        );
        assert_eq!(
            favorite_key("https://cdn-2.discordapp.com/attachments/1/2/a.gif?hm=3"),
            "https://cdn-2.discordapp.com/attachments/1/2/a.gif"
        );
        for kept in [
            "https://example.com/attachments/a.gif?ex=1",
            "https://cdn.discordapp.com/emojis/1.gif?ex=1",
            "https://notcdn.discordapp.com/attachments/1/2/a.gif?ex=1",
        ] {
            assert_eq!(favorite_key(kept), kept);
        }
    }

    #[test]
    fn keeps_a_favourites_thumbnail_as_vp9_unless_small() {
        let directory = tempfile::tempdir().unwrap();
        yapfast_discord::cache::keep_in(directory.path().join("discord-account.json"));
        let download = |url: &str, data: &[u8]| {
            let (path, mut file) = yapfast_discord::cache::gif_download(url).unwrap();
            std::io::Write::write_all(&mut file, data).unwrap();
            PassingFile::new(path)
        };

        // A large GIF becomes a WebM at the tiles' width, its frames timed
        // as they were.
        let large = noisy_gif(100);
        assert!(large.len() as u64 > KEPT_AS_IS);
        let url = "https://media.tenor.com/abc/large.gif";
        let kept = thumbnail(url, download(url, &large).path(), 32).unwrap();
        assert_eq!(yapfast_discord::cache::kept_gif(url), Some(kept.clone()));
        let webm = std::fs::read(&kept).unwrap();
        assert!(crate::video::is_video(&webm) && webm.len() < large.len() / 4);
        let picture = crate::chat::decode_picture_at(&kept, 32, 128).unwrap();
        assert_eq!((picture.width, picture.height), (32, 24));
        assert_eq!(picture.animation.as_ref().unwrap().delays, [80; 100]);
        assert_eq!(picture.frames().count(), 100);

        // A small one stays as it is, and so does one Discord's proxy made small.
        let small = noisy_gif(2);
        assert!(small.len() as u64 <= KEPT_AS_IS);
        let url = "https://media.tenor.com/abc/small.gif";
        let as_is = |url: &str, data: &[u8], small| {
            let file = download(url, data);
            keep_as_is(url, &Download { file, small }).map(|kept| std::fs::read(kept).unwrap())
        };
        assert_eq!(as_is(url, &small, false), Some(small));
        assert_eq!(as_is("sized", &large, true), Some(large.clone()));
        assert_eq!(as_is("not sized", &large, false), None);

        // Only what needs no encoding is fetched ahead.
        let (mp4, mut file) = yapfast_discord::cache::gif_download("video").unwrap();
        let start = [0, 0, 0, 24, b'f', b't', b'y', b'p'];
        std::io::Write::write_all(&mut file, &start).unwrap();
        assert!(is_own_thumbnail(&mp4, KEPT_AS_IS + 1));
        let large_file = download("large", &large);
        assert!(!is_own_thumbnail(large_file.path(), large.len() as u64));
        assert!(is_own_thumbnail(large_file.path(), KEPT_AS_IS));
    }

    #[test]
    fn tells_why_a_download_gave_up() {
        use yapfast_discord::api::TooLarge;
        assert_eq!(NoDownload::of(&TooLarge.into()), NoDownload::TooLarge);
        assert_eq!(NoDownload::of(&anyhow::anyhow!("gone")), NoDownload::Failed);
    }

    #[test]
    fn counts_what_a_start_fetched_ahead() {
        let mut ahead = FetchedAhead::default();
        ahead.count(Ahead::Fetched(10));
        ahead.count(Ahead::Fetched(5));
        ahead.count(Ahead::LeftForTile);
        ahead.count(Ahead::AlreadyKept);
        ahead.count(Ahead::Skipped);
        ahead.count(Ahead::Gone);
        ahead.count(Ahead::RateLimited);
        ahead.count(Ahead::Failed);
        assert_eq!((ahead.fetched, ahead.bytes), (2, 15));
        assert_eq!((ahead.skipped, ahead.gone), (1, 1));
        assert_eq!(
            (
                ahead.already_kept,
                ahead.left_for_tiles,
                ahead.rate_limited,
                ahead.failed
            ),
            (1, 1, 1, 1)
        );
    }
}
