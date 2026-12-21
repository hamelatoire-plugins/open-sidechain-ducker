# Open Sidechain Ducker

A sidechain ducker in VST3 and CLAP, in Rust with nice-plug. Read `docs/adr/0001-make-room-ducker-design.md` before changing the DSP: it records why the cut is a peaking bell, why its frequency is held at 150 Hz or above, and why the sidechain falls back to the main input.

## Commands

```sh
cargo test --lib
cargo xtask bundle sidechain_ducker --release
```

## Rules

- **Real-time safe `process`:** allocate nothing in `process` and never lock on the audio thread.
- **Bit-exact when idle:** a zero reduction or a zero gain returns the identity, exactly. Keep `a_quiet_key_leaves_the_signal_bit_exact` passing.
- **No NaNs out:** non-finite input is replaced by silence in the filter.
- **Low end solid:** the cut never sits below 150 Hz. Test the 25 to 82 Hz range when changing the filter.
- **Saved identities are permanent** once a version ships: parameter ids, the CLAP id and the VST3 class id. Nothing is shipped yet, so they can still change until the first release.
- **GPL-3.0-or-later:** a new dependency needs a GPL-compatible licence.
- Pull requests only into `main`.
