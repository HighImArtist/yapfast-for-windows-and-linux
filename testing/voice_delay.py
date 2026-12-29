"""Measures how late one client in a voice call hears the other, from the
microphone's samples to the speakers', and what became of the sound on the way.
scripts/measure-voice-delay runs it.

Everything runs on a PipeWire of its own, with null sinks for devices, so
nothing is heard and no real device is opened. Speech plays into one null sink,
which is the talking client's microphone; the listening client plays into the
other; one stream records both, sample for sample, and the delay is the lag
at which they match best.
"""

import argparse
import base64
import concurrent.futures
import ctypes
import itertools
import json
import os
import signal
import subprocess
import tempfile
import threading
import time
from pathlib import Path

import numpy as np

ROOT = Path(__file__).resolve().parent.parent
RATE = 48000
BLOCK = RATE // 100

WIREPLUMBER = """
wireplumber.profiles = {
  main = {
    hardware.audio = disabled
    hardware.bluetooth = disabled
    hardware.video-capture = disabled
    support.reserve-device = disabled
    support.portal-permissionstore = disabled
    script.client.access-portal = disabled
    support.logind = disabled
    support.snapd-permission-prompting = disabled
    hooks.default-nodes.state = disabled
    hooks.stream.state = disabled
  }
}
"""

# The way to the voice server and back: ms each way at best, what most packets
# take on top, what one in 250 may, and the share lost in percent, so many
# packets at a time.
NETWORKS = {
    "none": (0, 0, 0, 0, 1),
    "good": (10, 4, 0, 0, 1),
    "wifi": (12, 20, 60, 0.5, 1),
    "poor": (25, 45, 120, 3, 2),
}


class Sound:
    """A PipeWire and PulseAudio server of its own, with these null sinks."""

    def __init__(self, sinks):
        self.folder = tempfile.TemporaryDirectory(prefix="yapfast-delay-")
        folder = Path(self.folder.name)
        config = folder / "config/wireplumber/wireplumber.conf.d"
        config.mkdir(parents=True)
        (config / "no-devices.conf").write_text(WIREPLUMBER)
        run = folder / "run"
        run.mkdir(mode=0o700)
        self.env = {
            key: value
            for key, value in os.environ.items()
            if key not in ("DBUS_SESSION_BUS_ADDRESS", "PIPEWIRE_REMOTE", "PULSE_SERVER")
        } | {
            "XDG_RUNTIME_DIR": str(run),
            "PIPEWIRE_RUNTIME_DIR": str(run),
            "PULSE_RUNTIME_PATH": str(run / "pulse"),
            "XDG_CONFIG_HOME": str(folder / "config"),
            "XDG_STATE_HOME": str(folder / "state"),
        }
        self.servers = []
        for command, made in [
            ("pipewire", run / "pipewire-0"),
            ("wireplumber", None),
            ("pipewire-pulse", run / "pulse/native"),
        ]:
            log = open(folder / f"{command}.log", "w")
            self.servers.append(subprocess.Popen([command], env=self.env, stdout=log, stderr=log))
            until(lambda made=made: made is None or made.exists(), f"{command} didn't start")
        self.env["PULSE_SERVER"] = f"unix:{run}/pulse/native"
        for sink in sinks:
            self.run("pactl", "load-module", "module-null-sink", f"sink_name={sink}")
        until(
            lambda: all(f"{s}:monitor_FL" in self.run("pw-link", "-o") for s in sinks), "no sinks"
        )

    def run(self, *command):
        return subprocess.run(
            command, env=self.env, check=True, capture_output=True, text=True, timeout=20
        ).stdout

    def close(self):
        for server in reversed(self.servers):
            server.terminate()
        for server in self.servers:
            server.wait(10)
        self.folder.cleanup()


def until(done, error, seconds=10):
    end = time.monotonic() + seconds
    while not done():
        if time.monotonic() > end:
            raise RuntimeError(error)
        time.sleep(0.05)


class Recorder:
    """Records a channel from each sink's monitor, and when it began in Unix ms."""

    def __init__(self, sound, sinks):
        self.process = subprocess.Popen(
            [
                "pw-cat",
                "--record",
                "--raw",
                "--target",
                "0",
                "--format",
                "f32",
                "--rate",
                str(RATE),
                "--channels",
                "2",
                "--latency",
                "1024",
                "-P",
                "{ node.name = delay-recorder }",
                "-",
            ],
            env=sound.env,
            stdout=subprocess.PIPE,
        )

        def inputs():
            ports = sound.run("pw-link", "-i").split()
            return [port for port in ports if port.startswith("delay-recorder:")]

        until(lambda: len(inputs()) == 2, "the recorder has no inputs")
        for sink, port in zip(sinks, inputs(), strict=True):
            sound.run("pw-link", f"{sink}:monitor_FL", port)
        self.chunks, self.read, self.began = [], 0, float("inf")
        self.thread = threading.Thread(target=self.listen)
        self.thread.start()

    def listen(self):
        while chunk := os.read(self.process.stdout.fileno(), 1 << 16):
            self.chunks.append(chunk)
            self.read += len(chunk)
            self.began = min(self.began, time.time() * 1000 - self.read / 8 / RATE * 1000)

    def stop(self):
        self.process.send_signal(signal.SIGINT)
        self.thread.join(10)
        self.process.wait(10)
        data = b"".join(self.chunks)
        return np.frombuffer(data[: len(data) // 8 * 8], np.float32).reshape(-1, 2).T


def levels(samples):
    """RMS of each 10 ms, in dBFS."""
    blocks = samples[: len(samples) // BLOCK * BLOCK].reshape(-1, BLOCK).astype(np.float64)
    return 10 * np.log10(np.mean(blocks**2, axis=1) + 1e-12)


def talk(speech, seconds, noise):
    """Phrases of 1 to 4 s from recorded speech, with pauses the voice gate
    shuts in, over a microphone's own hiss. A long call hears them again."""
    rng = np.random.default_rng(3)
    source = np.fromfile(speech, np.float32)[30 * RATE : 330 * RATE]
    loud = levels(source)
    source = source * 10 ** ((-24 - np.percentile(loud, 90)) / 20)
    quiet = levels(source) < -48
    # Phrases run from one pause of 150 ms to another.
    pauses, run = [], 0
    for index, still in enumerate(quiet):
        run = run + 1 if still else 0
        if run == 15:
            pauses.append(index)
    phrases = [
        (start, end) for start, end in itertools.pairwise(pauses) if 100 <= end - start <= 400
    ]
    out = [np.zeros(2 * RATE, np.float32)]
    length = 2 * RATE
    for start, end in itertools.cycle(phrases):
        phrase = source[(start - 7) * BLOCK : (end - 7) * BLOCK]
        fade = np.linspace(0, 1, BLOCK, dtype=np.float32)
        phrase = phrase.copy()
        phrase[:BLOCK] *= fade
        phrase[-BLOCK:] *= fade[::-1]
        pause = np.zeros(int(rng.uniform(0.9, 1.6) * RATE), np.float32)
        if length + len(phrase) + len(pause) > seconds * RATE:
            break
        out += [phrase, pause]
        length += len(phrase) + len(pause)
    signal = np.concatenate(out)
    hiss = rng.standard_normal(len(signal)) * 10 ** (noise / 20)
    return (signal + hiss).astype(np.float32)


def lag(sent, heard, start, length, most):
    """How many samples after `start` in `sent` its next `length` are heard,
    and how well they match, from 0 to 1."""
    window = sent[start : start + length].astype(np.float64)
    area = heard[start : start + length + most].astype(np.float64)
    if len(window) < length or len(area) < length + most:
        return None
    size = 1 << int(np.ceil(np.log2(len(area) + length)))
    matched = np.fft.irfft(np.fft.rfft(area, size) * np.conj(np.fft.rfft(window, size)), size)[
        :most
    ]
    power = np.concatenate([[0], np.cumsum(area**2)])
    power = power[length : length + most] - power[:most]
    score = matched / np.sqrt(np.maximum(power, 1e-9) * np.sum(window**2) + 1e-12)
    best = int(np.argmax(score))
    return best, float(score[best])


def phrases(sent):
    """Where each phrase starts and ends, in blocks."""
    loud = levels(sent) > -45
    found, quiet, start = [], 99, None
    for index, block in enumerate(loud):
        if block:
            if start is None:
                start = index
            quiet = 0
            end = index
        else:
            quiet += 1
            if quiet == 50 and start is not None:
                if end - start > 40:
                    found.append((start, end))
                start = None
    return found


def delays(sent, heard, most=0.9):
    """Each phrase's delay in ms, 160 ms at a time: (into the phrase, delay)."""
    length, most = int(0.16 * RATE), int(most * RATE)
    result = []
    for start, end in phrases(sent):
        found = []
        for block in range(start, end - 12, 8):
            if np.max(levels(sent[block * BLOCK : block * BLOCK + length])) < -38:
                continue
            best = lag(sent, heard, block * BLOCK, length, most)
            if best and best[1] > 0.6:
                found.append(((block - start) * 10, best[0] / RATE * 1000))
        result.append(found)
    return result


def lost(sent, heard):
    """How much of the start of each phrase wasn't heard, in ms, and how much
    was missing inside the phrases, in ms a minute of speech."""
    starts, missing, spoken = [], 0, 0
    sent_db, heard_db = levels(sent), levels(heard)
    for start, end in phrases(sent):
        late = lag(sent, heard, start * BLOCK, min(end - start, 40) * BLOCK, int(0.9 * RATE))
        if late is None:
            continue
        behind = round(late[0] / BLOCK)
        # Compared by loudness alone, 10 ms either way: the phrase's own
        # quiet moments don't count.
        gain = np.median(
            heard_db[start + behind : end + behind][sent_db[start:end] > -35]
            - sent_db[start:end][sent_db[start:end] > -35]
        )
        first = None
        for block in range(start, end):
            there = heard_db[block + behind - 1 : block + behind + 2]
            silent = np.max(there) < sent_db[block] + gain - 20
            if sent_db[block] < -45:
                continue
            spoken += 1
            if first is None:
                if silent:
                    continue
                first = block
                starts.append((first - start) * 10)
            elif silent and np.max(there) < -60:
                missing += 1
    return starts, missing * 10 / max(spoken / 6000, 1e-9)


def decoded(path):
    """What reached the voice server, decoded, on the server's clock: samples
    and the time in Unix ms of the first, from each packet's arrival."""
    opus = ctypes.CDLL("libopus.so.0")
    opus.opus_decoder_create.restype = ctypes.c_void_p
    state = ctypes.c_void_p(opus.opus_decoder_create(RATE, 1, None))
    placed = []
    pcm = np.zeros(5760, np.float32)
    for line in open(path):
        at, _, _, _, payload = json.loads(line)
        data = base64.b64decode(payload)
        count = opus.opus_decode_float(
            state, data, len(data), pcm.ctypes.data_as(ctypes.c_void_p), 5760, 0
        )
        placed.append((at, pcm[: max(count, 0)].copy()))
    return placed


def played(path):
    placed, data, at = [], Path(path).read_bytes(), 0
    while at + 12 <= len(data):
        when = np.frombuffer(data, np.float64, 1, at)[0]
        count = int(np.frombuffer(data, np.uint32, 1, at + 8)[0])
        placed.append((when, np.frombuffer(data, np.int16, count, at + 12) / 32768))
        at += 12 + 2 * count
    return placed


def on_clock(placed, began, length):
    """Sound handed over a frame at a time, each when its last sample came,
    laid out on the recording's clock: a frame that came at t is heard from
    then on, after what came before it."""
    out, after = np.zeros(length, np.float32), 0
    for at, samples in placed:
        start = int((at - began) / 1000 * RATE)
        # Frames keep each other's pace; a pause starts anew.
        if abs(start - after) < RATE // 10 and after:
            start = after
        after = start + len(samples)
        if start >= 0 and after <= length:
            out[start:after] = samples
    return out


def summary(found):
    every = np.array([delay for phrase in found for _, delay in phrase])
    first = np.array([d for phrase in found for at, d in phrase if at < 160])
    settled = np.array([d for phrase in found for at, d in phrase if at >= 1000])

    def pick(values, share):
        return round(float(np.percentile(values, share)), 1) if len(values) else None

    return {
        "median": pick(every, 50),
        "p95": pick(every, 95),
        "worst": pick(every, 100),
        "first": pick(first, 50),
        "settled": pick(settled, 50),
        "windows": len(every),
    }


def measure(scenario, options):
    """One call: `scenario` names the talker's and the listener's settings."""
    name, network, talker, listener = scenario
    folder = Path(options.out) / name
    folder.mkdir(parents=True, exist_ok=True)
    sound = Sound(["mic", "ear", "idle"])
    relay = recorder = None
    clients, busy = [], []
    try:
        base, jitter, spikes, loss, burst = NETWORKS[network]
        relay = subprocess.Popen(
            [
                "bun",
                str(ROOT / "testing/voice_relay.ts"),
                "--base",
                str(base),
                "--jitter",
                str(jitter),
                "--spikes",
                str(spikes),
                "--loss",
                str(loss),
                "--burst",
                str(burst),
                "--packets",
                str(folder / "packets.jsonl"),
            ],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        port = relay.stdout.readline().strip()
        # A busy machine: the clients share two cores with four loops that
        # never sleep, and the rest of the machine stays as it was.
        pinned = ["taskset", "-c", options.cores] if options.busy else []
        for _ in range(4 if options.busy else 0):
            busy.append(subprocess.Popen(pinned + ["python3", "-c", "while True: pass"]))
        speech = talk(options.speech, options.seconds, options.noise)
        speech.tofile(folder / "speech.f32")
        for user, settings, source, sink in [
            ("11", listener, "idle.monitor", "ear"),
            ("12", talker, "mic.monitor", "idle"),
        ]:
            env = (
                sound.env
                | {
                    "PULSE_SOURCE": source,
                    "PULSE_SINK": sink,
                    "YAPFAST_TEST_AUDIO": "1",
                    "YAPFAST_CALL_SERVER": f"ws://127.0.0.1:{port}/voice",
                    "YAPFAST_CALL_USER": user,
                    "YAPFAST_CALL_SECONDS": str(options.seconds + 6),
                    "YAPFAST_LOG": "yapfast_discord::call_connection=debug,yapfast_core=debug",
                }
                | settings
            )
            if user == "11":
                env |= {"YAPFAST_CALL_MUTED": "1", "YAPFAST_CALL_PLAYED": str(folder / "played")}
            clients.append(
                subprocess.Popen(
                    pinned
                    + [
                        settings.get("BINARY", options.binary),
                        "--exact",
                        "discord_audio::one_end_of_a_call",
                        "--ignored",
                        "--nocapture",
                    ],
                    env=env,
                    stdout=open(folder / f"{user}.log", "w"),
                    stderr=subprocess.STDOUT,
                )
            )
            # Their clocks shouldn't tick together.
            time.sleep(0.5137)
        time.sleep(1)
        recorder = Recorder(sound, ["mic", "ear"])
        subprocess.run(
            [
                "pw-cat",
                "--playback",
                "--raw",
                "--target",
                "mic",
                "--format",
                "f32",
                "--rate",
                str(RATE),
                "--channels",
                "1",
                "--latency",
                "1024",
                str(folder / "speech.f32"),
            ],
            env=sound.env,
            check=True,
        )
        time.sleep(1)
        sent, heard = recorder.stop()
        relay.stdin.close()
        relayed = json.loads(relay.stdout.read())
        for client in clients:
            client.wait(20)
            if client.returncode:
                raise RuntimeError(f"a client failed; see {folder}")
    finally:
        for process in clients + busy + [relay]:
            if process and process.poll() is None:
                process.kill()
        if recorder and recorder.process.poll() is None:
            recorder.process.kill()
        sound.close()
    np.save(folder / "recorded.npy", np.stack([sent, heard]).astype(np.float32))
    total = delays(sent, heard)
    result = {"name": name, "network": network, "total": summary(total)}
    server = on_clock(decoded(folder / "packets.jsonl"), recorder.began, len(sent))
    mixed = on_clock(played(folder / "played"), recorder.began, len(sent))
    result["to_server"] = summary(delays(sent, server))
    result["to_mix"] = summary(delays(sent, mixed))
    starts, missing = lost(sent, heard)
    result["starts_cut_ms"] = [int(np.median(starts)), int(np.max(starts))] if starts else None
    result["missing_ms_per_minute"] = round(missing, 1)
    result["relay"] = relayed
    try:
        from pesq import pesq
        from scipy.signal import resample_poly

        # The first two minutes: it can't take a long call.
        parts = (resample_poly(sound[: 120 * RATE], 1, 3) for sound in (sent, heard))
        result["pesq"] = round(pesq(16000, *parts, "wb"), 2)
    except ImportError:
        pass
    (folder / "result.json").write_text(json.dumps(result, indent=1))
    return result


VOICE = {"YAPFAST_SUPPRESSOR": "deepfilternet"}
SCENARIOS = {
    "voice": VOICE,
    "rnnoise": {"YAPFAST_SUPPRESSOR": "rnnoise"},
    "key": VOICE | {"YAPFAST_MICROPHONE": "key"},
    "raw": {"YAPFAST_MICROPHONE": "raw"},
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", help="the yapfast-core test executable")
    parser.add_argument("speech", help="recorded speech, 48 kHz mono f32")
    parser.add_argument("--out", default=str(ROOT / "target/voice-delay"))
    parser.add_argument("--seconds", type=int, default=45)
    parser.add_argument("--noise", type=float, default=-68, help="the microphone's hiss, in dBFS")
    parser.add_argument("--at-once", type=int, default=4)
    parser.add_argument("--busy", action="store_true", help="keep the clients' cores busy")
    parser.add_argument("--cores", default="10,11", help="the cores --busy keeps busy")
    parser.add_argument("--set", action="append", default=[], help="NAME=VALUE for both clients")
    parser.add_argument(
        "scenarios",
        nargs="*",
        help="MICROPHONE:NETWORK, such as voice:good, and :TAG to repeat one",
    )
    options = parser.parse_args()
    extra = dict(setting.split("=", 1) for setting in options.set)
    chosen = options.scenarios or ["voice:good", "key:good", "raw:good", "rnnoise:good"]
    calls = []
    for text in chosen:
        microphone, network, *_ = text.split(":") + ["good"]
        settings = SCENARIOS[microphone] | extra
        calls.append((text.replace(":", "-"), network, settings, settings))
    with concurrent.futures.ThreadPoolExecutor(options.at_once) as pool:
        results = list(pool.map(lambda call: measure(call, options), calls))
    for result in results:
        total, server, mix = (result[key] for key in ("total", "to_server", "to_mix"))
        relay = result["relay"]
        print(
            f"{result['name']:16} median {total['median']} p95 {total['p95']}"
            f" worst {total['worst']}"
            f" | first {total['first']} settled {total['settled']}"
            f" | server {server['settled']} mix {mix['settled']}"
            f" | starts cut {result['starts_cut_ms']}"
            f" missing {result['missing_ms_per_minute']}"
            f" | pesq {result.get('pesq')} | {relay['network_ms']} lost {relay['lost']}"
        )


if __name__ == "__main__":
    main()
