# Bugs

[![CI](https://github.com/burbokop/bugs/actions/workflows/ci.yml/badge.svg)](https://github.com/burbokop/bugs/actions/workflows/ci.yml)

Bugs is an evolution sumulator

![alt text](https://github.com/burbokop/bugs/blob/master/preview.gif?raw=true)

## Dependencies

### Linux
```bash
sudo apt install libsdl2-dev libsdl2-ttf-dev libsdl2-gfx-dev
```

### Windows (MSVC)
Requires Visual Studio Build Tools (C++ workload), CMake, Python 3 and Ninja on `PATH` (shaderc is built from source;
an installed Vulkan SDK is used instead if `VULKAN_SDK` is set).
Use the MSVC toolchain (`rustup default stable-x86_64-pc-windows-msvc`).
SDL2, SDL2_ttf and SDL2_gfx are fetched and built by [cargo-vcpkg](https://crates.io/crates/cargo-vcpkg)
(pinned in `Cargo.toml`) and linked statically:
```bash
cargo install cargo-vcpkg
cargo vcpkg build
```

## Run
```bash
cargo run --release
```

### Create environment
```bash
cargo run --release -- new --env-preset circle --renderer sdl --kleiber
```
Add `--kleiber` to make metabolic rates grow with size^0.75 (Kleiber's law), so small bugs live faster. `--food-attraction-range <fraction>` sets how close (as a fraction of their average radius) food of the same resource must be to attract and merge (default 0.1). `--food-attraction-falloff constant` makes the pull the same over the whole range instead of falling off with the inverse square of the distance. Rules are saved with the world.

### Load environment
```bash
cargo run --release -- load --renderer sdl
```

## Run simulator
```bash
cargo run --release --package bugs-simulator
```

## Profile
```bash
sudo sysctl kernel.perf_event_paranoid=2
CARGO_PROFILE_RELEASE_DEBUG=true cargo flamegraph -b bugs
```

## Tune
Physiology constants live in `lib/src/bug.rs` (`physiology` module), founder genes in `lib/src/environment.rs`.
```bash
# population and metabolism statistics once per simulated minute
SEEDS=7,42 MINUTES=60 cargo test --release -p bugs-lib print_population -- --ignored --nocapture
# species signature distances (for speciation thresholds)
cargo test --release -p bugs-lib print_distance_distributions -- --ignored --nocapture
# bio reactor view of a simulated bug rendered into a file
SNAPSHOT=reactor.bmp cargo test --release --bin bugs render_reactor_snapshot -- --ignored
```

## Fuzz
```bash
rustup default nightly
cargo fuzz run limited_resource_environment
```
