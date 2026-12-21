# Open Sidechain Ducker

A sidechain ducker for bass, in VST3 and CLAP formats, written in Rust with
[nice-plug](https://codeberg.org/RustAudio/nice-plug). It makes room for a kick or a vocal: a bell
cut on the bass whose depth follows a sidechain key, so the mud band gets out of the way only
while the other instrument plays.

**Status: skeleton.** The DSP, parameters and tests are in; there is no editor yet (the host's
generic view is used), and no installers or release yet. See [docs/adr/0001-make-room-ducker-design.md](docs/adr/0001-make-room-ducker-design.md)
for the design and the plan.

## Controls

- **Frequency** (150 Hz to 1 kHz, default 350 Hz): where the cut sits. Held at or above 150 Hz so
  the bass's fundamental is never ducked.
- **Q** (0.3 to 4, default 1): how wide the cut is.
- **Max cut** (0 to 12 dB, default 6 dB): the deepest cut, at full key.
- **Threshold** (-60 to 0 dBFS, default -30): where the key starts to duck; the cut reaches its
  maximum 12 dB above it.
- **Attack** (0.5 to 50 ms) and **Release** (20 to 1000 ms): how fast the cut closes and opens.
- **Mix**: dry and ducked signal blended.

The key is the sidechain input when the host feeds one, and the main input otherwise.

## Building

```sh
cargo test --lib                                 # the ducker's tests
cargo xtask bundle sidechain_ducker --release    # target/bundled/SidechainDucker.vst3 and .clap
```

## Licence

GPL-3.0-or-later. See [COPYING](COPYING).
