# What this fork changes, next to Discord's app

Yapfast is by [wiredtenshi](https://github.com/wiredtenshi) and contributors:
[yapfast/yapfast](https://github.com/yapfast/yapfast). This page covers what the
fork adds on top, and where Discord's own app differs. The screenshots are of a
fake test server.

Discord's terms don't allow third-party clients. Some things below go past what
Discord's app offers for free, which adds to that risk.

## Side by side

| | This fork | Discord's desktop app |
|---|---|---|
| Microphone equalizer | 10 bands, 6 presets | None built in |
| Compressor on your microphone | Yes, with a limiter | No setting for it |
| Stereo microphone, width, balance | Yes | No setting for it |
| Your voice's bitrate | 8 to 384 kbps, your choice | The channel's, set by the server |
| Echo cancellation, gain control | Each its own switch | Yes |
| Noise suppression | DeepFilterNet or RNNoise | Krisp |
| Screen share frame rate | Up to 120 fps | Up to 60 fps, the higher settings with Nitro |
| Screen share size | Up to 1440p or the screen's own | The higher sizes with Nitro |
| Voice panel | Drag it anywhere, lock it | Fixed |
| Connection readout | Always in the title bar | Behind a click in a call |
| Memory | Far less (no browser engine) | Several hundred MB |

Discord's app has what this one doesn't: official support and no risk to your
account, mobile apps, Activities, video backgrounds and its own updates.

## Microphone

Settings, Voice & Video.

![Equalizer and dynamics](../images/fork/equalizer.png)

![Voice processing switches](../images/fork/voice.png)

## Screen sharing

90 and 120 fps in the share menu, captured through PipeWire at the rate sent,
with a higher bitrate cap past 60 fps and an 8 Mbit/s start so motion doesn't
begin blocky. You only get 120 fps from a screen that refreshes at 120 Hz or
more, and the person watching needs a client and a screen that show it.

## Window and layout

The client draws on the GPU by default. Measured on a private 144 Hz display
while scrolling: about 138 frames a second with 2% slow frames, against 46%
slow frames drawing on the processor. It uses about twice the memory that way.

![The client](../images/fork/chat.png)
