# General information

## Portability
- The repo is obligate to be compilable and runnable on all main desktop platforms (linux, windows, mac)
- Additionally it should support mobile platforms (android, ios) and web. If not it should be specified here with list of feature blocking the support.
### Features blocking the support of mobile/web platforms
- blank

## Performance optimization
Performance work follows these steps:
1. **Profile the application.** Build it with debug info (`cargo build --profile profiling`) and run it under `perf`, loading the save next to the binary:
   ```bash
   perf record -e cycles:u --call-graph dwarf -F 999 -o perf.data -- target/profiling/bugs load --renderer sdl
   ```
   If there is no save yet (`target/profiling/save.json`), create a world instead with `new --env-preset circle --renderer sdl --kleiber`. User space events (`cycles:u`) need no root rights, but `kernel.perf_event_paranoid` must be at most 2 (Debian's default is 3: `sudo sysctl kernel.perf_event_paranoid=2`, or put it in `/etc/sysctl.d/` to keep it after a reboot). The user interacts with the window (moves around, zooms, selects bugs, lets the simulation run) and closes it.
2. **Analyse the profile** (`perf report -i perf.data --no-children --stdio`, and with `--children` for whole call trees) and find the bottlenecks.
3. **Scope.** On a feature branch, only the overhead added by the feature is fixed. Unrelated performance problems found by the profile are written to `docs/issues.md` for later.
4. **Benchmarks first.** For every bottleneck to fix, a criterion benchmark is written (`lib/benches`) which measures it, and a baseline is saved before the fix (`cargo bench -p bugs-lib --bench bug_benchmark -- --save-baseline <name>`).
5. **Fix**, and compare with the baseline (`-- --baseline <name>`).

Whole simulation steps of a big world are measured with the headless simulator, which runs a number of steps from a save and prints the average step time (pinned to a performance core, see `lib/benches`):
```bash
cargo build --release -p bugs-simulator
taskset -c 2 target/release/bugs-simulator load target/profiling/save.json --check-memory-usage false --steps 1000
```
`Float` is `f32` since December 2026: the 3 579 bug world went from 6.92 to 5.51 ms per step.

# Features

Legend:
* ☐ - not yet done
* ☑ - done

### Restructure spec.md ☐
- feature should be moved from spec.md to docs/features/[feature_name].md
- issues.md content sould be moved to docs/enhansments/[enhancement_name].md

### Linux/Windows support ☐
- ci must cover linux and windows msvc
- ci uses stable channel of the specific version set (except fuzz tests which can not be done otherwise)
- application should have a way to authomatically fetch windows dependencies (like SDL libs)
- application should be runnable on linux/windows and behave exactly the same.

#### Design details
- CI (`.github/workflows/ci.yml`): `build` job runs on ubuntu-22.04, ubuntu-24.04 and windows-2025 (msvc) in release and debug on the stable channel pinned by `matrix.channel`. The last step builds the fuzzer (`cargo fuzz build`, `--dev` for debug) on every os and build type; it is the only step on nightly, pinned by `matrix.fuzz_channel`.
- Windows (msvc) SDL dependencies: `sdl2` gets `use-vcpkg` and `static-link` features only for `cfg(all(windows, target_env = "msvc"))`. SDL2, SDL2_ttf and SDL2_gfx are listed in `[package.metadata.vcpkg]` with a pinned vcpkg commit and the `x64-windows-static-md` triplet. `cargo install cargo-vcpkg && cargo vcpkg build` fetches and builds them into `target/vcpkg`; the resulting executable depends only on system dlls.
- Known differences between platforms:
  - text uses the system monospace font, so it looks different per platform.
  - `sin`/`cos`/`atan2`/`ln` (lib) and `powf` (simple_neural_net activation) come from the platform libm, which may differ in the last bit, so the same seed is not guaranteed to produce the same simulation on linux and windows. Fix: use the `libm` crate.

### Mac support ☐
- ci should cover mac os

### Android support ☐
- ci sould cover android

### Web support ☐
- ci should cover web asm

### Resources ☑
- Each bug has resources map (key: resource enum, value: non negative number) instead of energy value.
- There are genes that allow consumption of certain resources from environment
- There are genes that allow convertion of certain resources into another.
- There should be view of bugs bio reactor where resources convertion graph is displayed and process of convertion is animated. This view is displayed below neural net view
- There is a hard coded graph that contains recipes, which resource can convert into another and what genes are responsible to it
- bug can control convertion of specific resource by neural net (rate of convertion for each recipe is an output of the net)
- Some resources are expeled as waste. Which ones - also determined by genes
- There is a special resource (like ATP) that is used for motion
- There is a special resource (like Protein) that is used for growth. A bug has a special resource storage for it and can invest some amount of this resource from main resource map into this storage. Bug size is determined by how much growth resource is invested into this special storage. The size of this growth storage is determined by size in genes. Rate of investment is controlled by neural net
- Birth energy storage is replaced by birth resource map. The child is born with the content of this map as its resources map. Child souhld have some resources invested into growth to have a size.
- When bug dies, All resources are expeled into the environment as food. Protein invested into growth also is converted into food
- Food generated by food source is something like "Slow hydrocarbons"
- Bug can drain resources from another bug causing them to be expelled into environment as food if it has a specific gene allowing that. Rate is controlled by a neural net output. It can also drain resources invested into growth. When a bug is draining resources from another there is an animation that looks like a line between two bugs and filled circles moving along the line from one bug to another
- Resource storage capacity is determined by the bug size
- All processes that use or transform resources, like movement, bio reactor work, growth investment, lose some amount of resource as heat

#### Design details

**Resources** (`lib/src/resources.rs`): `Hydrocarbon`, `Sugar`, `Atp`, `Protein`, `Acetate`, `Ammonia`.
- There is no dedicated waste resource. Waste is a role: a by-product of one bug's bio reactor is a resource that another bug may consume. This creates cross-feeding niches.
- `Hydrocarbon` is the only thing food sources produce.
- `Atp` pays for motion, rotation and basal metabolism.
- `Protein` is invested into growth and embryos.

**Recipes** (amounts per unit of reaction; the missing mass is lost as heat):

| Recipe | Conversion |
|---|---|
| digestion | 1 Hydrocarbon → 0.9 Sugar |
| fermentation | 1 Sugar → 0.3 Atp + 0.6 Acetate |
| acetate oxidation | 1 Acetate → 0.8 Atp |
| protein synthesis | 1 Sugar + 0.5 Atp → 1.2 Protein |
| catabolism | 1 Protein → 0.6 Sugar + 0.3 Ammonia |
| ammonia assimilation | 0.3 Ammonia + 0.6 Sugar + 0.2 Atp → 1 Protein |

Constraints on the recipe graph (checked by tests):
- Every by-product is an input of some recipe, so there are no dead ends.
- ATP and protein are reachable from hydrocarbon alone, so no lineage depends on another one's by-products to survive.
- Running a recipe never increases the total amount of stored resources.

**Body.** A bug has a body made of a growth storage (invested protein) and a resource map.
- Size is proportional to growth.
- Resource capacity (the total of the map) is `K * growth`, with `K` a global constant, not a gene. Because capacity is linear, splitting an embryo into equal twins always gives valid bodies.
- If growth shrinks (drain) and the map exceeds capacity, the excess is expelled.
- Basal metabolism costs ATP in proportion to size. It also includes the upkeep of metabolic machinery: every enzyme level, consumption gene and drain strength costs ATP per second (times size) whether it is used or not. This creates pressure to drop unused pathways, like real organisms paying for tissue and organs, and keeps these genes from growing without bound. The upkeep constants are in `bug::physiology`. While it can't be paid, the bug starves: it burns growth at a fixed rate that doesn't depend on size, so a starving bug dies in bounded time.
- A bug dies when it reaches max age or when its growth falls below half of the largest growth it ever had (and below a small absolute minimum). Starving or drained bugs don't shrink indefinitely.

**Gene interpretation.** Mutation treats all genes the same, and genes may become negative.
- Ability genes (enzyme levels, consumption rates, drain strength) are read as `max(0, x)`: a negative value switches the ability off, and a disabled ability costs no upkeep. Loss-of-function mutations are therefore possible, and a silenced gene drifts freely until a mutation switches it back on.
- All other genes are read as `abs(x)`, because their sign has no meaning.

**Genes** (named layout in `lib/src/genome.rs`):
- max size: the max growth storage
- newborn size
- embryo size per parent size (the birth target)
- embryo growth share
- 6 provision weights
- 6 consumption rates
- 6 waste thresholds
- 6 enzyme levels, one per recipe
- drain strength
- max age, vision range, color

**Neural net** (24 → 16 → 16; 29 inputs since Kinematic):
- New inputs:
  - fill of each resource
  - total fill
  - growth fill
  - embryo fill
  - appetite for the nearest food: the consumption gene of its resource (since Kinematic food holds one resource; it was the edible fraction of the food before)
  - whether this bug is being drained
- New outputs:
  - rate of each recipe (fraction of the enzyme level)
  - growth investment rate
  - drain rate
  - expel rate (how eagerly waste is expelled)
- Rate outputs (recipes, growth, drain) are read as `max(0, x)`, so a negative activation switches a process off.
- The embryo charging output is signed: positive charges the embryo, negative reabsorbs it.
- Note: neuron biases are subtracted, so they act as thresholds.

**Food.**
- Food holds a single resource (since Kinematic, see there); its radius depends on its amount.
- A bug only sees and eats food it can consume. Each consumption gene sets the rate for one resource.
- Expelled resources (waste, overflow, drained resources) are collected in a buffer and dropped as pellets, one per resource, once the buffer reaches 1.0 × the bug's size (at least 0.1; it was 0.5 and 0.05 before Kinematic, doubled to have fewer, bigger pellets). A bug never sees or eats pellets it dropped itself.
- A corpse is dropped as pellets, one per resource, containing everything: the resource map, growth (as protein) and the embryo.

**Waste.** For each resource, a waste gene sets a threshold as a fraction of capacity. Anything above the threshold is expelled. A threshold ≥ 1 means "never expel".
- The net's expel output (0..1) scales the thresholds of waste resources by `1 − expel`. At 0, genes alone decide; at 1, everything genes mark as waste is expelled.
- Genes decide which resources are waste and the net decides when: resources with a gene threshold ≥ 1 are never expelled, regardless of the output.

**Babies.** The parent carries an embryo, which has its own body (growth + resource map) and its own chromosome.
- The embryo's chromosome is mutated once at conception (the first charge), so the child's genes are known while charging.
- The charging rate (net output) is split by the embryo growth share gene:
  - one part invests protein into embryo growth;
  - the other part moves provisions, split by the provision weights, into the embryo map, limited by `K * embryo growth`.
  - Whatever doesn't fit stays in the parent.
- Twins: `n = clamp(birth target / child newborn growth, 1, MAX_TWINS)`. Embryo growth is capped at `n * min(target / n, child max growth)`.
- When the cap is reached, `n` twins are born and the embryo is split equally between them.
- A negative charging rate reabsorbs the embryo instead. Its growth (as protein) and provisions move back into the parent's map, taken proportionally, limited by the parent's capacity, and with heat loss. An emptied embryo is aborted, and the next positive charge conceives a new one. This lets a bug survive when resources are scarce.
- When the parent dies, the embryo's resources and growth are expelled with the corpse.

**Drain.**
- A bug with the drain gene, and a positive drain output, makes a bug it touches (the one its hit box overlaps the most, since Kinematic) expel resources as food.
- The drained amount is taken proportionally from the target's map, growth and embryo; growth is expelled as protein.
- The drainer gains nothing directly. It, or anyone else, may eat the resulting food, which enables scavenger niches.
- The target's net gets a "being drained" input.

**Heat.** Every process loses part of what it uses:
- motion and basal metabolism turn all of their ATP into heat;
- recipes lose their missing mass;
- growth investment and embryo charging lose a fixed fraction.

Heat is not stored; the heat rate is displayed.

**UI.**
- The left panel shows the resource map, growth, embryo and heat rate.
- The bio reactor view below the neural net view shows:
  - resource nodes, filled according to their amount;
  - recipe hubs;
  - growth, embryo, food intake and expelled nodes;
  - edges with dots whose speed shows the current flow.
- In the SDL environment renderer, food is colored by composition, and drain is drawn as a line with dots moving from the target to the drainer.
- The Vulkan environment renderer only draws chunk densities, so it has no drain animation.

**Founders** (hand made initial bugs) are wired so that:
- digestion always runs;
- fermentation runs when ATP is low;
- protein synthesis runs when there is spare ATP;
- growth investment runs when there is protein;
- embryo charging starts when the bug is almost grown up. Below that, the same neuron makes them reabsorb the embryo, so a starving, shrinking bug eats its embryo.

Both founders also steer towards visible food. They expel acetate and ammonia. Their acetate oxidation output is already wired, but the enzyme gene is 0, so a single mutation unlocks full respiration.

Physiology constants live in `bug::physiology`. To tune them, use `cargo test --release -p bugs-lib print_population -- --ignored --nocapture`, which prints population and metabolism statistics.

**Saves.** Saves made before this feature are not compatible.

### Rendering performance ☐
Profiling (perf, December 2026) showed about a quarter of the main thread spent rendering. The cheap fixes are done: cached font bytes, double-buffered canvases, bit masks for "can eat", distance checked first in nearest searches, only food in visible chunks is drawn, transparent connections of the neural net view are skipped, huge circle outlines (food sources) are skipped or clipped to the view. What remains:
- **SDL software rendering.** The world, neural net and bio reactor views are drawn by SDL into CPU surfaces (`Canvas<Surface>`). A DWARF profile (`perf record --call-graph dwarf`, December 2026) attributed most SDL time to anti-aliased lines of the neural net view and to the outline of the "circle" preset's food source; both are fixed. If the neural net view shows up again, its connection layer could be rendered once and reused while the brain, canvas size, zoom and selected node don't change. A larger step would be drawing the world view with the GPU instead of SDL surfaces: planned as "GPU renderer".
- **Per-frame derived values.** Fonts are still parsed from bytes on every frame. They could be cached per size. (Food radius is cached since Kinematic.)
- **Rendering benchmarks.** The renderers live in the app binary, which has no benchmark harness. Moving them into a library target would allow criterion benchmarks of a frame.

### Spatial search ☐
The nearest food search is limited by memory, not by arithmetic. Profiling (perf, December 2026) after the cheap fixes showed it at ~19% of the main thread, with the top cost being reading each food item's position. For every bug, every step, the search walks through all food of a 256×256 chunk (hundreds of items near the world center). Each `Food` is about 90 bytes (id, position, six resource amounts, emitter), so reading only its position still loads a whole cache line per item, while a vision range of 100 covers less than half of a chunk.
- ☑ **Smaller food chunks with an exact ring search.** Done as part of Kinematic (which needs food queries around every moving object): food chunks are 64×64, chunk storage is sparse, and the search scans rings of chunks outwards until no closer item can exist. It also checks the distance before the (more expensive) vision filter. Searches in dense worlds became 4-10× faster.
- **Positions stored separately.** Each chunk keeps a compact array of positions (16 bytes per item) next to the items, so the scan reads about six times less memory. Results stay identical, but `ChunkedVec` must keep both arrays in sync on insert, remove and move.
- Both can be combined. Measure with the `find_nearest_food` and `environment 30 steps` benchmarks.

The nearest bug search has the same problem, and it grows with population density. A later profile (December 2026, a world with denser populations) showed it at ~15% of the main thread, next to ~20% for food. It scans all bugs of the searching bug's chunk, so its cost grows roughly with the square of the local density. It is even more memory bound than the food search: bugs are stored as `Rc<RefCell<Bug>>`, so reading a bug's position follows a pointer to a separate allocation and checks the borrow flag.
- Both ideas above apply to bugs as well. Positions stored compactly per chunk help most here, because they avoid the pointer chasing entirely; the borrow check (which skips the searching bug itself) can then run only for the few bugs within vision range.
- `ChunkedVec` is shared by food and bugs, so the change can serve both searches. Bugs move every step, so their positions array would be updated as part of the per step re-chunking (`ChunkedVec::shuffle`).
- Measure with the `find_nearest_bug` benchmarks too.

**December 2026: positions stored separately (bugs only) and a cheaper traversal.** Bug chunks keep a copy of each bug's position (`StoredBug`), updated in the decision loop and after the physics pass. It made the dense `find_nearest_bug` benchmarks 5× faster, but real worlds barely: measured there, a search checks only 3-14 items in 1-4 chunks (vision ranges ~120-260). Their cost was per search: ring iterators, chunk distance tests, looping over every chunk position in reach, and the vision arc test (`atan2`, `asin`, angle normalization per item). These were replaced by index computed ring keys, a comparison based distance test, the occupied bits of coarse cells masked to the chunks in reach, and a vector based arc test. Positions stored separately for food are left: food searches also check only 5-9 items. Giant items (coarse cells whose items reach over a quarter of a cell, e.g. blobs of merged food with a radius of hundreds) are listed and checked on their own by searches and area queries: one global maximum extent used to widen every search and query in the world (in the 3 day world two blobs of radius 554 and 164 made each food search scan 25 coarse cells). What is left of the search cost is mostly `HashMap` lookups of coarse cells and chunks (~4-6% of a big world step with the physics queries); a slab of chunks indexed from the coarse cells would avoid the chunk lookups. The `nearest searches of all bugs` benchmark measures searches in an evolved world, but check changes with the simulator on real saves: the benchmark world's ranges cover few chunks.

### Multithreading ☐
Use more cores for big populations (3000+ bugs). Measured in December 2026 with the headless simulator (the 3 579 bug world and a 3 day world): the per bug decisions (nearest searches, brain, metabolism) are ~50-55% of a step, the physics pass, applying requests and reclustering the rest. In the app the simulation and the rendering share the UI thread: rendering takes ~23% of it in the 3 day world (F3 turns rendering off: 1000 vs 1300 steps per second).

The work goes in phases, each committed and measured on both saves with the simulator:
1. **Thread-safe world.** Bugs stop being `Rc<RefCell<Bug>>`, which can't be shared or sent across threads. The bug chunk entries (`StoredBug`) keep copies of everything searches read about other bugs (position, collision shape, color, reach, body shape, decoration), so a search never borrows another bug. Each bug draws from its own random number stream, seeded from the world's seed, its id and the step, so results don't depend on the order or the number of threads.
2. **Decisions in three phases** over all bugs, instead of each bug looking around, thinking, acting and moving in one go:
   - *perceive*: the nearest food and bug searches; the brain input is encoded into an input array indexed by brain slot;
   - *think*: the forward pass of the brain bank (see 3), into an output array indexed by brain slot;
   - *act*: metabolism, growth, embryo, waste, requests and the bug's own motion.

   Every bug decides from the world as it was at the start of the step (today bugs later in the loop see earlier bugs already moved). This changes behaviour: runs differ from earlier versions, but stay deterministic.
3. **Brain bank.** The weights of all brains live in one contiguous array, input-major and in one copy, one slot per bug, instead of a `Box<Brain>` per bug. The think phase walks it from start to end, so the hardware prefetcher streams it and brains are limited by memory bandwidth instead of memory latency. In the 3 579 bug world a forward pass takes ~29 ns with the weights in cache, but `Brain::proceed` costs ~130-180 ns per bug in a step, mostly waiting for memory; the bank's ~10 MB per step take ~0.2 ms at typical bandwidth, against ~0.6 ms now.
   - A birth appends a slot, a death frees one: the last slot moves into it (its bug's slot index is updated), so the bank stays dense. Brains change only at birth and by irradiation.
   - In `simple_neural_net` the bank is a new type next to `PerceptronLayer`, whose API stays as it is.
   - Computing the nets as one big net (matrix multiplication with BLAS or matrix units) doesn't help: these are fast because each weight serves many inputs, but every bug has its own weights, used once per step. No two of the 619 bugs of the 3 day world share a brain; in the 3 579 bug world twins share one in groups of 2-8.
4. **Parallel phases.** Perceive and act run in parallel over bugs, think over contiguous ranges of the bank: each thread streams its own range and writes its own outputs. The simulation thread takes part in the work (a work stealing pool, e.g. rayon). Requests are collected per bug and applied in bug order. Think scales until memory bandwidth is saturated (likely 3-4 threads), perceive and act with the cores. Expected: ~1.9× per step on the 8 performance cores, ~2× on all 20; the sequential part caps it at ~2.2×.
5. **Simulation thread.** The step loop moves off the UI thread. For each frame the simulation thread publishes a snapshot (what is visible: positions, rotations, shapes, colors; the selected bug's details for the brain, bio reactor and species views), built only when a frame is requested. Tools (nuke, add food, spawn bug) and other changes of the world become messages applied between steps. Rendering stops taking time from the simulation (~+30% in the 3 day world). The renderer trait takes the snapshot instead of `&Environment`; the SDL renderer changes only as much as that needs.

Later, a parallel physics pass (the world split into regions resolved independently, deterministic at their borders) would raise the parallel part to ~80-85%: ~3.5-4× on 20 cores.

### GPU renderer ☐
A new renderer drawing the world view on the GPU with custom shaders, in a new look. It comes after Multithreading (it draws from the simulation thread's snapshots).

- **Why.** In the app the simulation and the rendering share the UI thread (two Slint timers): drawing takes ~23% of it in the 3 day world (F3: 1000 vs 1300 steps per second). The simulation thread (Multithreading, phase 5) gives the simulation that time back; the GPU renderer then keeps the UI thread nearly idle, so the core it used is free for the decision workers, and keeps the frame rate up in big worlds (the CPU can't draw 330 000 food items at 30 frames per second when zoomed out).
- **The frame goes straight into Slint's scene.** The existing Vulkan renderer draws on the GPU, reads the frame back into a CPU buffer and Slint uploads it to the GPU again: that keeps the upload (~19% of the UI thread in the December 2026 profiles), adds a readback waiting for the GPU, and would recover only about half of the rendering cost. Instead the renderer draws into a texture Slint shows without a round trip: OpenGL (Slint 1.8's renderer is OpenGL based, so it can show an OpenGL texture) or wgpu (Slint's wgpu integration is newer: check which Slint version can import a wgpu texture, an upgrade from 1.8 is likely). To be decided before the work starts.
- **Instanced drawing from the snapshot.** The per object data of the snapshot (position, rotation, shape, colors and whatever the look needs) is uploaded as instance buffers as it is; shaders draw the objects. The snapshot format is settled with the look, so it is designed once.
- **Snapshot size.** Building the snapshot costs the simulation a few ns per visible object: negligible at normal zoom, ~1-2 ms per frame zoomed out over the 3 579 bug world (330 000 food items). Only what is visible goes into it, and zoomed out views draw simplified (e.g. food density instead of single items).
- **What stays on the UI thread per frame:** taking the latest snapshot (the simulation thread publishes it, the UI never locks the world), uploading the instance data (a memory copy, a few MB per frame zoomed out over a big world), Slint itself (layout, text, widgets), and the side views (neural net, bio reactor, phylogeny), which stay CPU drawn unless moved to the GPU later. Overall a few percent of a core.
- **The SDL renderer stays** as a reference and a fallback for machines without a usable GPU, in its current look (the new look needs custom shaders). It changes only as much as the renderer trait does (snapshot instead of `&Environment`).
- **The look** (to be written): the new look of bugs, food, the background, selection and tools, and which debug overlays are kept (chunk display, vision arcs, drain links).
- **Tuning** (to be written): how the look is tuned, without recompiling.

### Kinematic ☑

The inspiration for this feature comes from several problems. First one is that, bugs and food items often ovelrap and you can not nither see nor select them. The second is that food items often are very small, and amount of them is very high, which affects performance. And finally, adding some physics would make the simulation feel more alive. This feature idea is to create some simple fast kinematic physycs engine that does not allow bugs and foods to occupy the same space and a mechanism to reducing amount of foods by joining small items into a bigger one.

- there are different shapes of bugs determined by genes: capsule, pointy capsule, rectangle with smooth corners, prolonged hexagon with smooth corners, diamond with smooth corners.
- there are decorations determined by genes. short evenly distributed hairs, long tentacles with rope physics, flagelum, no decoration.
- all objects (bugs, food) in the environment have position, velocity and mass. And function to apply force. friction force is applied to each object with non zero velocity on each tick and is proportional to object velocity and size. bugs now apply force instead of changing position in order to move. rotation also works with acceleration.
- collision works by calculating escape vector taking into account shapes of the interracting objects. Each object (bug, food) participating in collision, recieves acceleration in the direction of this vector. absolute value of acceleration is calculated taking into account mass. that way if bug bumps into another one or a food item, it should kick it and decelerate. objects with more mass are harder to move that way. collision box sould be slightly smaller than hit box for feeding / draining. Otherwise it becomes impossible. Visual border should be the same as hit box for feeding / draining. (hit box refers to specific shape of interracting objects, not a rectangle).
- food items of same resource type that overlap or touch join into one with sum energy over time which should increase performance by reducing total number of them. thay have small attractive force to each other if close enough (lets say 1/10 of min or average of their sizes) to increase chance of merging.
- the feature should be implemented with no performance penalties (if possible). preferable without using external libraries, but if there are some that offer significant performance compared to "self made" ones, thay are worth considering.

#### Design details

**Shapes** (`lib/src/shape.rs`). Every shape is a convex core polygon (1 to 6 vertices) inflated by a rounding radius. A capsule is a segment plus a radius, food is a point plus a radius. One routine gives the separation of any two shapes: SAT over edge normals when the cores overlap, vertex to edge distances when they don't, minus the radii.
- Body shapes: capsule, pointy capsule, rounded rectangle, prolonged hexagon, diamond. Capsules and hexagons wider than long lie across the heading.
- **2d bodies with 3d scaling.** Bodies are drawn and collide as 2d outlines, but they have a depth: their shorter axis (a square is a cube, a slender body a rod, a wide one a plank lying across). Volume is outline area × depth × fullness (rounded rectangle 1, capsules π/4, hexagon 0.75, diamond 2/3).
- **Protein pays for volume** (`VOLUME_PER_GROWTH`), whatever the shape and proportions, so lengths grow with the cube root of growth. A founder (growth 10, a capsule half as wide as long) is 24 long and 12 wide. Metabolism, capacity and rates still scale with growth ("tissue"), only the geometry follows volume. Real scaling laws follow: strength per mass falls with length, top speed grows with it, motion costs per distance and mass fall with length².
- **Kleiber's law (optional).** In worlds created with `--kleiber` (a rule saved with the world, `environment::Rules`; off by default and in older saves), metabolic rates (bio reactor, eating capacity, growth and embryo investment, drain, basal metabolism and upkeep) grow with `size^0.75` (`KLEIBER_EXPONENT`) instead of the size: per unit of tissue small bugs digest, grow and burn faster. Founders (size 1) are unaffected. Calibration runs enable it with `KLEIBER=1`.
- **Proportions gene.** Half width / half length is `2^gene`, the gene clamped to `±3` (8 times longer than wide to 8 times wider). One gene: volume is fixed by protein, so width and length are not independent.
- Newborn growth is `1.25 ×` its gene (it was 2.5), so founders bear 4 twins instead of 2.
- The body outline is the visual border and the hit box for eating and draining. The collision shape is the same core with the rounding radius reduced by `0.2 ×` the shorter half axis, so a bug resting against food or another bug still overlaps it with its hit box. Food collides with its visual circle (so small food never appears inside big food); see `issues.md` for bugs.

**Genes.** Five shape genes and four decoration genes (none, hairs, tentacles, flagellum); the largest gene of each group wins, so a mutation can switch them. Founders are capsules without decorations.

**Vision of food by its edge.** A bug sees food whose edge is within its vision range and any part of which is within its vision arc (the arc widens by the food's angular radius), and the nearest food is the one with the nearest edge. Before, big food whose center was out of range or out of the arc was invisible, even when the bug touched it. The search knows how far food reaches (chunks keep the largest radius of their items), so it stays exact. Bugs are still seen by their centers (bug chunks don't track how far bugs reach), which matters less: bugs are much smaller than vision ranges. It costs ~4.5% of a step on the fixed world benchmark (part of it is bugs going for big food they missed before); `find_nearest_food` benchmarks are ~35% slower than with center distances, still 3-4 times faster than before Kinematic.

**Brain.** The distance inputs to the nearest food and bug are `sqrt(gap / vision range)`, where the gap is between the collision surfaces (0 when touching), so a bug can learn where contact happens whatever the sizes and shapes, with fine resolution close to it. They used to be distances between centers. The nearest bug input gets its shape (4 one-hot inputs, capsule is all zeros) and decoration (3 one-hot inputs, none is all zeros) next to its color, for friend or foe detection. Decorations are otherwise cosmetic. The brain has 29 inputs (two were unused before), `brain_forward` costs ~11% more.

**Kinematics** (`lib/src/physics.rs`). Bugs and food have a position, a velocity and a mass: a bug's body, embryo and pending expelled resources, a food item's amount.
- Drag of food is `-c v` with `c = 0.7 × radius`. Everything is integrated exactly (exponential relaxation), which stays stable for long steps.
- **Drag of bugs comes from the body outline** (`shape::BodyGeometry`, computed once per bug for its shape and proportions): every piece of the outline facing the motion pushes the medium away, with drag growing with the square of how directly it faces the motion, plus a little skin friction (`SKIN_FRICTION = 0.03` of a directly facing surface). Bugs have a forward drag (the front), a sideways drag (the sides) and a rotational drag. They scale with the length (rotation with its cube) and with `BODY_DRAG = 10.66`, calibrated so a founder has a forward drag of 120 as before. At equal area, a slender body (4:1) has ~2.8 times less forward drag than a wide one (1:4), and a pointed front less than a flat one.
- **Muscles.** A bug applies the force reaching the wanted speed along its heading within 0.3 s (`MOTION_RESPONSE_TIME`) and holding it against drag, at most `5.83 ×` its cross-section across the heading (frontal width × depth, `MAX_THRUST_PER_CROSS_SECTION`), as muscle strength grows with its cross-section: top speed is the largest thrust / forward drag, ~7 for a founder, more for bigger, slender and pointed bodies, less for wide and blunt ones. Drag growing with length (not area) is the 3d law of small swimmers in a viscous medium, so it stays. Sideways velocity just decays with the sideways drag.
- The thrust's work (`|force × distance|`) costs `1e-6` ATP per unit (`MOTION_ATP_PER_WORK`), ~0.0006 per unit of distance for a founder cruising at 5. Faster motion and more drag cost more per distance. It used to be `0.0005 × size` per distance.
- The wanted angular velocity is `2 × the remaining turn` (per second), capped by the rotation velocity output (`ROTATION_GAIN`). It used to be `0.1 ×`: with inertia and a bug that keeps moving, such a slow turn makes it circle around food beside it instead of reaching it.
- Rotation works like the thrust: the torque reaches the wanted angular velocity within 0.2 s (`ROTATION_RESPONSE_TIME`) and holds it against the rotational drag; the moment of inertia is mass × the squared radius of gyration of the body (from its outline). Its work costs `1.15e-7` ATP per unit (`ROTATION_ATP_PER_WORK`). At equal area, bodies with proportions far from 1:1 turn much harder; a founder pays ~0.0006 per radian turning at 1 rad/s, as before.
- Within one step a driven velocity may reach the wanted one but not pass it, so long steps don't oscillate. Without enough ATP the force is scaled down.
- Collisions don't spin objects.

**Physics pass** (`lib/src/environment/physics_pass.rs`), at the end of every step, after requests:
- bugs and awake food move;
- "movers" (bugs and awake food) are paired by sweep and prune along x, and with sleeping food by looking up food chunks around them (chunks keep the largest radius of their items, so big food is found by its edge);
- overlapping collision shapes are pushed apart along the escape vector: 80% of the overlap beyond a slop of 0.01 is corrected, split by inverse mass, plus an inelastic impulse. A bug kicks light food and slows down, heavy objects barely move. Collisions are inelastic so a bug pushing food keeps touching (and eating) it;
- objects at the same position (twins, pellets) separate in a pseudo random, deterministic direction.

**Sleeping food.** Food slower than 0.05 that wasn't touched in the step falls asleep. Touched food keeps its velocity even when slow (before, it was zeroed, so a pull adding less than 0.05 per step never moved anything). Sleeping food is never checked against other sleeping food, so food at rest costs nothing. Newly placed food starts awake so its overlaps are resolved. Awake food is tracked per chunk.

**Eating and draining by touch.** The physics pass also finds hit box contacts. A bug eats any edible food touching its hit box, in any direction. Each touching item can be eaten at `0.075 ×` the contact's length (the item's diameter, at most the bug's length) per second and unit of consumption gene (`EAT_RATE_PER_CONTACT_LENGTH`; a founder touching a typical item eats 0.3 per second, as before), and the total is limited by the eating capacity, `0.9 ×` metabolic size per second (`EAT_CAPACITY_PER_SIZE`). So a wide body touching many items in dense food eats faster than a slender one. It drains the bug its hit box overlaps the most. Vision only feeds the brain. The eat range is gone, and with it the issue that bugs couldn't eat what they touch but don't see. Founders keep moving slowly near food, because they have to touch it.

**Food** holds one resource. Corpses and pellets are dropped as one item per resource, placed so they don't overlap (pellets behind the bug).
- Touching food of the same resource merges into the heavier item: amounts add up, the position is the center of mass and momentum is conserved. The emitter is kept if both had the same one, otherwise it's cleared.
- Food of the same resource closer than a tenth of the average of their radii attracts (the lighter item accelerates by 2 at contact, falling off with the inverse square of the distance between the centers; the world rule `--food-attraction-falloff constant` keeps it the same over the whole range), so close items tend to merge: a crumb next to a big blob attracts from far enough to be swept in (with the smaller radius it had to almost touch it). The range is a world rule (`--food-attraction-range`, default 0.1, saved with the world) for experiments. Attraction acts when one of the items is awake (just placed, moving or touched in a collision): every new item is checked against its neighbours once, and items being pulled stay awake until they merge, so in a world created with a given range no two resting items lie within it. Only changing the range of an existing world leaves resting pairs within range that never attract: setting 20 times the default on the big profiled world merged 0.01% more of its food in 300 steps, while a new nested rects world with range 1.5 has 30-36% fewer food items in its first 10 minutes (and ~3 times as much moving food, which makes young worlds slower; per bug costs are the same once the population grows). Food count hardly affects performance anyway (searches cost by chunks looked up, resting food is free in the physics pass). In the default preset the number of food items drops by ~20% in the first minute and keeps falling as food clumps.

**Chunks.** Chunk storage is sparse (a hash map of non-empty chunks with a deterministic hasher, iterated in sorted order, so loading a save keeps the order of items; the sorted order is kept up to date instead of sorting on every iteration). Food chunks are 64×64, bug chunks 256×256. Chunks are grouped 8×8 into coarse cells which count their items and know their largest item: nearest searches walk coarse cells ring by ring and skip empty regions as a whole, so searches in barren regions, with long vision ranges or with giant food around cost a handful of lookups. Area queries of the physics pass look chunks up directly when the area is small.

**Rendering.** The SDL renderer draws bodies as their outlines (a border extending inwards, in a contrasting color: the opposite hue, dark on light bodies and light on dark ones), the diet mode as sectors, short swaying hairs, a waving flagellum and tentacles simulated as verlet ropes. Ropes are simulated by the renderer only for bugs it draws, so they cost the simulation nothing. Clicks select the bug whose body is under the pointer. The Vulkan renderer only draws chunk densities.

**Performance.** Measured with `environment 30 steps` (a different world after the change, so per bug step): 1.33 µs before Kinematic, ~1.2 µs with the first version, ~1.6 µs since bodies have 3d scaling (small bugs became larger, so they touch more food: `fixed world 30 steps`, the same bugs and food in both versions, got ~10% slower; caching the length can't save more). The evolved world is denser now too (177 bugs at 20 minutes instead of ~85), which costs more per bug. The physics pass costs about a third of a step; faster nearest searches pay for it. The nearest searches in nearly empty worlds (`big, far` benchmarks) are slower in absolute terms (30 → 290 ns), which is negligible.

**Body plan balance (open).** `body_plan_competition` (an ignored test) starts the default world with 25 founder lineages of every shape and proportions and prints which survive; `print_population` prints body plans too. Results with 3d scaling, eating by contact length and Kleiber's law enabled (seeds 7 and 42):
- All five shapes coexist for at least an hour, in both seeds (the winners differ, diamonds do worst).
- Proportions are selected: slender bodies dominate in the long run. Eating by contact length keeps wide bodies alive longer (seed 42: 15 wide at 30 minutes instead of 2) but they still decline.
- The default world peaks at ~600 bugs and settles at 30-75 after an hour (~75 before physical motion). That level is set by how much hydrocarbon the food sources produce: after the boom bugs eat ~0.01 per second, about what they burn, and most remaining food is acetate nobody eats yet. Halving the price of motion didn't raise it. At that population size drift decides which lineages survive.
- In the default world nothing but capsules appears within 2 hours: a founder's capsule gene is 1, so another shape needs several mutations.

**Profiling (December 2026).** Following the performance optimization process, a `perf` profile of the application on a circle preset save (2017 bugs, 43 460 food items, most bugs in barren regions: 75% of food searches find nothing) showed the nearest food search at 37% of the simulation thread: walking rings of mostly empty 64×64 chunks, widened by the largest food radius (135, one blob). Benchmarks were added for it (`find_nearest_food (dense, one giant)`, `find_nearest_food (sparse, long sight)`, `iterate bugs (2000 bugs, spread)`; `fixed world 30 steps` now warms up first, it used to measure the initial merging of overlapping food). Fixed with coarse cells, the kept chunk order and recomputing body lengths only when growth changes: long sight searches -97%, searches with a giant -39%, iterating spread bugs -64%, food searches of that save -55% (searches finding nothing -65%); dense searches unchanged, the fixed world within noise (+2%).

A second profile (December 2026) of a young nested rects world (78 bugs, 16 890 food items of which 16 383 acetate pellets that founders can't eat) showed the food search at 32% of the simulation thread, scanning inedible items one by one, and the physics pass at 25%. Benchmarks added: `find_nearest_food (mostly inedible)`, `physics pass x30 (fixed world)`. Fixes: chunks and coarse cells keep the union of the resources of their items, and the food search skips those with nothing the bug eats (-32% on the benchmark, -76% for that world's searches); bug and resting food pairs are only resolved if the food touches the bug's hit box (most candidates don't); the thrust and torque limit reuses the exponential of the relaxation. The fixed world benchmark has much more moving food than real worlds (1030 of 4333 items after warming up, 25 of 16 890 in the profiled world), so it overstates the physics pass, which takes ~24 µs per step for 78 bugs in the profiled world.

A third profile (December 2026) of a big nested rects world (3 579 bugs spread thinly, 330 701 food items over 133 075 chunks, 91% acetate which most bugs evolved to eat) showed the food search at 16%: with a huge chunk map every lookup misses the cache, and most chunks within a bug's reach are empty. The physics pass was 22%, most of it per bug work. Benchmarks added: `find_nearest_food x3000 (sparse world)`, `physics pass x10 (sparse world)` (`benchmark_internals::proceed_physics` now advances the step counter: the food index refresh runs every 256 steps and ran on every pass of the benchmark before). Fixes: coarse cells keep an exact 64 bit map of their occupied chunks, so searches and area queries don't look empty chunks up; bugs cache their body polygon and bounding radius with their length; motion is paid without a temporary log; the brain and the brain log are boxed (a bug went from ~8 KB to ~1.2 KB, so passes over all bugs touch fewer cache lines). Sparse world food searches -18%, physics pass -16%, dense nearest bug search -41%; a step of the profiled world 6.18 → 5.89 ms. The rest of a step there is mostly outside the feature: the brain (~18%), metabolism and species clustering (see `issues.md`).

A fourth profile (December 2026) of a nested rects save with food attraction range 8 (1 186 bugs, 100 056 food items) showed the physics pass dominating. With a wide range almost all food is pulled at once (in a benchmark world 98% of it is awake), so there are tens of thousands of attracting pairs per step. Benchmark added: `physics pass x30 (wide attraction)` (the fixed world with range 8 and some big blobs). Fixes: bugs no longer reach for food with the attraction margin (only food attracts food); bounds are exactly the attraction distance (half the range on each side); instead of widening every search around awake food by the attraction distance of the largest item, searches scale the extents of chunks and coarse cells, so a crumb looks far only around big food; merging and attraction look each item up once; a pull's velocity change adds up on the mover and is written once per pass; woken chunks aren't re-inserted for food already moving. Wide attraction physics pass -64% (8.7 → 3.1 ms); default range benchmarks unchanged. What remains is inherent: ~30 000 attracting pairs per pass among ~2 200 moving items. The profile of the benchmarks also showed that creating a world from randomly placed food was quadratic: every new chunk was inserted into the middle of the kept chunk order. The order is now sorted once after the chunks are built (`create world (130 000 food items)`: 517 → 25 ms).

**Compared with before Kinematic** (December 2026, the same synthetic worlds in both versions: random bugs and 130 000 food items, steps after a warm up): 3 000 bugs spread over 40 000 × 40 000: 2.36 → 4.83 ms per step; 3 000 bugs over 4 000 × 4 000: 6.10 → 9.11 ms; 1 000 bugs over 4 000 × 4 000: 1.77 → 2.49 ms. In growing default worlds a bug step costs up to ~50% more at small populations and about the same at ~350 bugs. Most of the difference is the physics pass (new work: ~0.4 µs per bug per step in sparse worlds) and the exact, edge based food search, which is slower than the old inexact one in sparse worlds (it is several times faster in dense ones). Bugs now move right after their decisions, in the same visit (as before Kinematic: later bugs of a step see the new positions of earlier ones), and only bugs which left their chunk are rechunked: a step of the big profiled world 5.90 → 5.59 ms. A filter of empty coarse cells was tried and dropped: in real worlds almost every coarse cell around a bug holds food.

**Saves.** Saves made before this feature are not compatible.
