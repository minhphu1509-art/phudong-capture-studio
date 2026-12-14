# Third-party notices

PhuDong Capture Studio uses open-source Rust crates. The direct dependencies in this build are:

| Component | Version | License |
| --- | ---: | --- |
| ab_glyph | 0.2.33 | Apache-2.0 |
| anyhow | 1.0.105 | MIT OR Apache-2.0 |
| arboard | 3.7.0 | MIT OR Apache-2.0 |
| auto-launch | 0.6.1 | MIT |
| chrono | 0.4.46 | MIT OR Apache-2.0 |
| directories | 6.0.0 | MIT OR Apache-2.0 |
| eframe | 0.38.0 | MIT OR Apache-2.0 |
| egui | 0.38.0 | MIT OR Apache-2.0 |
| enigo | 0.6.1 | MIT |
| global-hotkey | 0.11.0 | Apache-2.0 OR MIT |
| image | 0.25.10 | MIT OR Apache-2.0 |
| open | 5.4.5 | MIT |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib |
| rfd | 0.18.0 | MIT |
| rqrr | 0.11.0 | (MIT OR Apache-2.0) AND ISC |
| serde | 1.0.230 | MIT OR Apache-2.0 |
| serde_json | 1.0.157 | MIT OR Apache-2.0 |
| tray-icon | 0.28.0 | MIT OR Apache-2.0 |
| windows | 0.61.3 / 0.62.2 | MIT OR Apache-2.0 |
| winresource | 0.1.34 | MIT |
| xcap | 0.10.1 | Apache-2.0 |

Transitive Rust dependencies and their exact versions are recorded in `Cargo.lock`; their license texts are available from their respective crate packages on crates.io.

The embedded Noto Sans Regular and Bold fonts are distributed under the SIL Open Font License 1.1.

FFmpeg and Tesseract are optional external tools and are not bundled in the portable package. If they are added as sidecars for a future distribution, their own license obligations must be included with that distribution.
