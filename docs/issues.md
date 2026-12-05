# Issues

Known problems to fix later. Each has a short description, the reason it isn't fixed yet and a possible fix.

### Bugs are drawn larger than they collide

A bug's collision shape is its outline (the hit box) shrunk by a margin (`COLLISION_MARGIN_PER_HALF_AXIS`, 0.2 of the shorter half axis). The margin is what lets a bug eat and drain: resting against food or another bug, its hit box still overlaps it. Food has no margin (its collision circle is its visual one), so food never appears inside other food. But two bugs resting against each other overlap visually by both margins, and food touching a bug appears slightly inside it.

It isn't fixed yet because eating and draining rely on the overlap.

**Possible fixes** (outline = collision shape = hit box for bugs too):
- **Contact tolerance.** A bug eats or drains when the gap between collision surfaces is below a small contact distance (e.g. 0.3, or 2% of its length). Collisions keep resting objects within the slop of each other, so pushing against food counts as contact. Nothing visible changes.
- **Suction.** Without a margin, food a bug stops pushing glides away and contact breaks. A small attraction between a bug and edible food it touches (like the attraction between food of the same resource) would hold the food while it is eaten, rewarding bugs that stop at food (they evolve to: the brain's food distance is the gap between collision surfaces).
- **A mouth** (optional). Only the front part of the outline eats and drains: steering matters more, wide sweepers get the whole front edge. It reverses part of "eat anything you touch", so it is a design decision of its own.

### Performance problems found by profiling (December 2026)

`perf` profiles of the application (a circle preset save: 2017 bugs, 43 460 food items; a young nested rects world: 78 bugs, 16 890 food items; a big nested rects world: 3 579 bugs, 330 701 food items) found these costs outside the Kinematic feature, so they weren't fixed on its branch:
- **Brain: ~12% of the simulation thread** (the forward pass ~8%, `Brain::proceed_verbosely` ~4%). Every bug stored all activations of its net every step (`BrainLog`), but only the selected bug's are ever shown. Fixed: bugs keep only the last input, the log is recomputed on demand (2.7% faster steps in the big world, after the switch of `Float` to `f32` which made steps ~20% faster).
- **Species clustering: ~5% of the samples on the efficiency cores** (`Signature::distance` from `ClusteringSpeciation::find_clusters` during reclustering).
- **Brain in big worlds: ~18% of the simulation thread** in a world of 3 579 bugs (forward pass ~11%, `proceed_verbosely` ~5%; since then `Float` is `f32`, the brain log is computed on demand and the forward pass is 62% faster with input-major weights in `simple_neural_net`: the whole step got ~25% faster, most of it from `f32`). Together with metabolism, bug decisions are half of a step there; they are independent per bug, so running them in parallel would be the biggest lever for large populations (bugs are `Rc<RefCell<Bug>>`, which can't be shared across threads, and each bug needs its own random seed to stay deterministic).
- **Nearest bug search: ~12% of the simulation thread** in a young nested rects world with only 78 bugs. Fixed (December 2026): bug chunks keep a copy of each bug's position (`StoredBug`), and the chunk traversal shared with the food search got cheaper. A real search checks only 3-14 items, so its cost was the traversal (ring iterators, chunk distance tests, looping over every chunk position in reach) and the vision arc test (`atan2` per item), not reading the items. Whole steps: the 3 579 bug world 4.67 → 3.94 ms, the 3 day world 1.469 → 1.083 ms.
- **Drawing food: ~15% of the samples on the efficiency cores** (nested rects profile) in SDL_gfx `filledCircleColor`, drawing every visible food item as a filled circle pixel by pixel.
- **Rendering: ~19% of the main thread's samples** in the GPU driver and SDL: the SDL canvas is uploaded into a new Slint image (`tex_sub_image_2d` via femtovg) every frame. See "Rendering performance" in `spec.md`.
