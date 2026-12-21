# 0001: A make-room ducker for bass, on a sidechain key

Status: proposed

## Context

A bass sits in the same band as a kick, a snare, a guitar's low mids and a vocal's chest. The usual fix is a static EQ cut, which takes the bass's body away all the time. What a mix needs is a cut that only happens while the other instrument plays. This plugin is that: a bell cut on the bass whose depth follows a key signal, usually the kick or the vocal on a sidechain input.

It is a sibling of `open-auto-filter` (ADR 0007 there: sidechain on an auxiliary input) and the bass pedalboard's delay ducking (its ADR 0042) and reverb ducking (its ADR 0032). The rules are the family's: GPL-3.0-or-later, nice-plug and egui, zero added latency, an allocation-free `process`, a bit-exact bypass when off, no NaNs or denormals out, and saved identities (parameter ids, CLAP id, VST3 class id) fixed once shipped.

## Decision

A **stereo-linked bell cut** whose gain is the negative of a reduction computed from a key envelope. Concretely:

1. **Key.** The sidechain input's peak envelope when a sidechain is connected, otherwise the main input's (so the plugin still works on an insert with no sidechain routed). Both channels are summed to mono for detection, so the cut is the same on left and right.
2. **Envelope.** A peak follower with attack and release in ms, the same shape as `open-auto-filter`'s envelope follower (ADR 0005 there: the follower works in dB).
3. **Reduction.** A soft gain computer: 0 dB below the threshold, rising linearly over a fixed 12 dB knee to the **Max cut** at 12 dB over. The reduction is `max_cut_db × fraction`.
4. **Cut.** An RBJ peaking filter at **Frequency** with width **Q** and gain `-reduction` dB, applied to the main signal. With no reduction the filter is the identity (not a near-identity), so a quiet key leaves the signal bit-exact.
5. **Mix.** A dry/wet mix, so the cut can be blended in.

The default band is **350 Hz, Q 1.0, Max cut 6 dB, threshold -30 dBFS, attack 5 ms, release 150 ms**: the mud band where a kick and a bass fight, and where a vocal's chest does.

### Keeping the low end solid

- **Frequency floor of 150 Hz.** The control can't go below it. The bell's skirt at 40 Hz is small, and the tests measure it, so the fundamental of a low E (41 Hz) and the 25 Hz track range are not ducked by the default settings.
- **No low-band key.** The key is the whole signal, not a band. A kick's energy is low, so the detector will react to it; that is the point, and the cut's band is what keeps the bass's lows.
- **Bit-exact when off or quiet.** Depth 0, mix 0, or no reduction leaves the input unchanged.

### Options considered

| Option | Why not (for now) |
|---|---|
| **Multiband (band-split) ducking** that ducks only the bands above a crossover | Cleaner low end, but two crossovers and a band split per channel, and a latency or phase question for the mix. Revisit once listening shows the bell is not enough. |
| **Static EQ with a key-triggered shelf** | Same as the bell with a different shape; the bell is simpler and fits the one-control "make room" idea. |
| **Ducking the whole signal (gain only)** | That is a compressor with a sidechain, which `open-compressor` already is. The point here is to remove the band, not the level. |
| **Per-sample coefficient updates** | Costs a trig call per sample per channel. The skeleton updates coefficients once per block; the block size is small enough that the gain steps are inaudible on a bass, but listening decides this (see the plan). |

## Consequences

- Zero latency, and no footswitch changes it. The cut is an IIR, so it adds no delay.
- Saved state is parameters only: no separate persist keys beyond the advanced view and preset name (same as the family).
- The CLAP id and VST3 class id are new and permanent once released; they are set in the first PR that ships a version, not before.

## Plan

1. **This PR: the skeleton.** Parameters, the key envelope, the gain computer, the peaking cut, and tests for the bypass, the gain computer's curve, the low-band protection, and no allocation in `process`. No editor yet, so the host's generic view is used.
2. **Editor.** A stompbox-style window matching the family: a curve showing the cut at the current frequency, a key meter, and the knobs. Check it at the minimum size.
3. **Build and bundle.** The CI workflow from `open-auto-filter`, with this plugin's names and installer packages (ADRs 0006 to 0010 and 0023 there), and the CLAP id and VST3 class id set then.
4. **Listening.** On a real bass against a kick and a vocal: whether 350 Hz / 6 dB is the right default, and whether the bell or the band split is needed.
5. **Presets and README.** Factory presets for kick-under-bass and vocal-over-bass.

## Open questions

- Whether the key should have a high-pass so a sub-heavy kick doesn't trigger the cut on the sub alone. Listening decides.
- Whether to offer a "listen to the key" switch, to hear what triggers the cut.
