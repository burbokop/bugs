# Issues

Known problems to fix later. Each has a short description, the reason it isn't fixed yet and a possible fix.

### Bugs are drawn larger than they collide

A bug's collision shape is its outline (the hit box) shrunk by a margin (`COLLISION_MARGIN_PER_HALF_AXIS`, 0.2 of the shorter half axis). The margin is what lets a bug eat and drain: resting against food or another bug, its hit box still overlaps it. Food has no margin (its collision circle is its visual one), so food never appears inside other food. But two bugs resting against each other overlap visually by both margins, and food touching a bug appears slightly inside it.

It isn't fixed yet because eating and draining rely on the overlap.

**Possible fixes** (outline = collision shape = hit box for bugs too):
- **Contact tolerance.** A bug eats or drains when the gap between collision surfaces is below a small contact distance (e.g. 0.3, or 2% of its length). Collisions keep resting objects within the slop of each other, so pushing against food counts as contact. Nothing visible changes.
- **Suction.** Without a margin, food a bug stops pushing glides away and contact breaks. A small attraction between a bug and edible food it touches (like the attraction between food of the same resource) would hold the food while it is eaten, rewarding bugs that stop at food (they evolve to: the brain's food distance is the gap between collision surfaces).
- **A mouth** (optional). Only the front part of the outline eats and drains: steering matters more, wide sweepers get the whole front edge. It reverses part of "eat anything you touch", so it is a design decision of its own.
