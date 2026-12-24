# What Earlybird changed

This is [unsafe-libopus](https://crates.io/crates/unsafe-libopus) 0.2.0, the Opus codec translated from C to Rust, with
one mistake of the translation corrected. `src`, `LICENSE` and `README.md` are otherwise as published. The project's
own tests are left out, and `Cargo.toml` with them in mind.

`src/silk/PLC.rs` and `src/silk/CNG.rs` make up the sound that covers for a missing packet of speech. Both limit each
sample to what 16 bits can hold. The C code's lower limit is `(opus_int16)0x8000`, which is -32768. The translation had
`0x8000`, which is +32768, so every sample came out as the loudest there is: a blast of noise whenever a packet was
late or lost, or someone stopped talking. Both files now use `silk_int16_MIN`, the -32768 they already define.

`a_gap_is_never_filled_with_a_blast` in `crates/earlybird-voice` fails without this. When a release of unsafe-libopus
passes it, delete this folder and the `[patch.crates-io]` entry in the main `Cargo.toml`.

`cargo audit` and `cargo deny` look up advisories for libraries that come from crates.io, so they do not cover this copy.
Look for news of unsafe-libopus and Opus by hand when updating dependencies.
