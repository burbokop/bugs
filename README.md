# Bugs

[![CI](https://github.com/burbokop/bugs/actions/workflows/ci.yml/badge.svg)](https://github.com/burbokop/bugs/actions/workflows/ci.yml)

Bugs is an evolution sumulator

![alt text](https://github.com/burbokop/bugs/blob/master/preview.gif?raw=true)

## Run
```bash
cargo run --release
```

### Create environment
```bash
cargo run --release -- new --env-preset circle --renderer sdl
```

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
