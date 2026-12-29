// A voice server for two or more clients, for measuring how late one hears
// the other: scripts/measure-voice-delay runs it. It speaks as much of
// Discord's voice gateway, version 8, as a call needs, without DAVE, and
// passes each client's audio on to the others through a network it makes up.
//
//   bun testing/voice_relay.ts [--port 0] [--base MS] [--jitter MS]
//     [--spikes MS] [--loss PERCENT] [--burst N] [--packets FILE]
//
// Packets take `base` ms each way plus up to `jitter`, more often little than
// much, and one in 250 up to `spikes` more. They never overtake each other, as
// they rarely do on the way to a voice server. `loss` percent never arrive,
// `burst` at a time. It prints its port, and once its standard input closes, what
// packets went through. `packets` lists each Opus packet as it came in: a
// JSON line with the time in Unix ms, its SSRC, sequence, timestamp and bytes.
import { createCipheriv, createDecipheriv } from "node:crypto";
import { createWriteStream } from "node:fs";
import { parseArgs } from "node:util";

const { values: args } = parseArgs({
  options: {
    port: { type: "string", default: "0" },
    base: { type: "string", default: "0" },
    jitter: { type: "string", default: "0" },
    spikes: { type: "string", default: "0" },
    loss: { type: "string", default: "0" },
    burst: { type: "string", default: "1" },
    packets: { type: "string" },
  },
});
const [base, jitter, spikes, loss, burst] = [args.base, args.jitter, args.spikes, args.loss, args.burst].map(Number) as number[];
const packets = args.packets ? createWriteStream(args.packets) : undefined;

type Client = {
  user: string;
  ssrc: number;
  key: Buffer;
  counter: number;
  peer?: { address: string; port: number };
  /** Speaking since: others hear of it as they connect. */
  speaking?: number;
};
type Socket = Bun.ServerWebSocket<{ client?: Client }>;
const sockets = new Set<Socket>();
let ssrcs = 1000;
const counted = { came: 0, unopened: 0, lost: 0, sent: 0 };
const late: number[] = [];

/** The same numbers each run, so runs compare. */
let seed = 0x2545f491;
function random() {
  seed ^= seed << 13;
  seed ^= seed >>> 17;
  seed ^= seed << 5;
  return (seed >>> 0) / 2 ** 32;
}

function open(packet: Buffer, key: Buffer): Buffer | undefined {
  const clear = 12 + (packet[0]! & 0x0f) * 4 + (packet[0]! & 0x10 ? 4 : 0);
  if (packet.length < clear + 20) return undefined;
  const nonce = Buffer.alloc(12);
  packet.copy(nonce, 0, packet.length - 4);
  const decipher = createDecipheriv("aes-256-gcm", key, nonce);
  decipher.setAAD(packet.subarray(0, clear));
  decipher.setAuthTag(packet.subarray(packet.length - 20, packet.length - 4));
  try {
    return Buffer.concat([packet.subarray(0, clear), decipher.update(packet.subarray(clear, packet.length - 20)), decipher.final()]);
  } catch {
    return undefined;
  }
}

function seal(packet: Buffer, to: Client): Buffer {
  const nonce = Buffer.alloc(12);
  nonce.writeUInt32BE(to.counter++ >>> 0, 0);
  const cipher = createCipheriv("aes-256-gcm", to.key, nonce);
  cipher.setAAD(packet.subarray(0, 12));
  const sealed = Buffer.concat([cipher.update(packet.subarray(12)), cipher.final()]);
  return Buffer.concat([packet.subarray(0, 12), sealed, cipher.getAuthTag(), nonce.subarray(0, 4)]);
}

/** When the last packet from a client arrives, so none overtakes it. */
const arrives = new Map<number, number>();
let losing = 0;

function pass(from: Client, plain: Buffer) {
  if (losing === 0 && random() < loss / 100 / burst) losing = burst;
  if (losing > 0) {
    losing--;
    counted.lost++;
    return;
  }
  const now = performance.now();
  const held = base + jitter * random() ** 3 + (spikes && random() < 1 / 250 ? spikes * random() : 0);
  const due = Math.max(now + held, arrives.get(from.ssrc) ?? 0);
  arrives.set(from.ssrc, due);
  const send = () => {
    late.push(performance.now() - now);
    for (const { data } of sockets) {
      const to = data.client;
      if (!to?.peer || to === from) continue;
      counted.sent++;
      udp.send(seal(plain, to), to.peer.port, to.peer.address);
    }
  };
  if (due - now < 0.5) send();
  else setTimeout(send, due - now);
}

const udp = await Bun.udpSocket({
  hostname: "127.0.0.1",
  socket: {
    data(socket, data, port, address) {
      if (data.length === 74 && data.readUInt16BE(0) === 1) {
        const ssrc = data.readUInt32BE(4);
        for (const { data: { client } } of sockets) if (client?.ssrc === ssrc) client.peer = { address, port };
        const answer = Buffer.alloc(74);
        answer.writeUInt16BE(2, 0);
        answer.writeUInt16BE(70, 2);
        answer.writeUInt32BE(ssrc, 4);
        answer.write(address, 8, "ascii");
        answer.writeUInt16BE(port, 72);
        socket.send(answer, port, address);
        return;
      }
      if (data.length <= 32 || (data[0]! & 0xc0) !== 0x80 || (data[1]! & 0x7f) !== 120) return;
      const at = performance.timeOrigin + performance.now();
      const ssrc = data.readUInt32BE(8);
      const from = [...sockets].map((ws) => ws.data.client).find((client) => client?.ssrc === ssrc);
      if (!from) return;
      counted.came++;
      const plain = open(data, from.key);
      if (!plain) {
        counted.unopened++;
        return;
      }
      packets?.write(JSON.stringify([at, ssrc, plain.readUInt16BE(2), plain.readUInt32BE(4), plain.subarray(12).toString("base64")]) + "\n");
      pass(from, plain);
    },
  },
});

function message(ws: Socket, text: string) {
  const { op, d } = JSON.parse(text);
  const say = (to: Socket, op: number, d: unknown) => to.send(JSON.stringify({ op, d }));
  const others = [...sockets].filter((other) => other !== ws && other.data.client);
  if (op === 0) {
    const ssrc = (ssrcs += 3);
    ws.data.client = { user: String(d.user_id), ssrc, key: Buffer.from(crypto.getRandomValues(new Uint8Array(32))), counter: 1 };
    say(ws, 2, { ssrc, ip: "127.0.0.1", port: udp.port, modes: ["aead_aes256_gcm_rtpsize"] });
  } else if (op === 1) {
    const client = ws.data.client!;
    say(ws, 4, { mode: "aead_aes256_gcm_rtpsize", secret_key: [...client.key], dave_protocol_version: 0, audio_codec: "opus", video_codec: "VP8" });
    for (const other of others) {
      say(other, 11, { user_ids: [client.user] });
      const { user, ssrc, speaking } = other.data.client!;
      say(ws, 11, { user_ids: [user] });
      if (speaking) say(ws, 5, { user_id: user, ssrc, speaking });
    }
  } else if (op === 3) {
    say(ws, 6, d);
  } else if (op === 5) {
    const client = ws.data.client!;
    client.speaking = Number(d.speaking) || client.speaking;
    for (const other of others) say(other, 5, { user_id: client.user, ssrc: client.ssrc, speaking: d.speaking });
  }
}

const server = Bun.serve<{ client?: Client }>({
  hostname: "127.0.0.1",
  port: Number(args.port),
  fetch(req, server) {
    return server.upgrade(req, { data: {} }) ? undefined : new Response("a voice server\n");
  },
  websocket: {
    open(ws) {
      sockets.add(ws);
      ws.send(JSON.stringify({ op: 8, d: { heartbeat_interval: 13_750 } }));
    },
    message: (ws, text) => message(ws, String(text)),
    close: (ws) => void sockets.delete(ws),
  },
});
console.log(server.port);
for await (const _ of Bun.stdin.stream());
late.sort((a, b) => a - b);
const at = (share: number) => Number((late[Math.floor(share * (late.length - 1))] ?? 0).toFixed(1));
console.log(JSON.stringify({ ...counted, network_ms: { median: at(0.5), p99: at(0.99), most: at(1) } }));
packets?.end(() => process.exit(0));
if (!packets) process.exit(0);
