# Issues

Known problems to fix later. Each has a short description, the reason it isn't fixed yet and a possible fix.

### Bugs can't eat or drain what they touch but don't see

A bug only eats the nearest edible food it **sees** (`Bug::proceed`, "eating": `find_nearest_food_in_vision_arc`, then a reach check). Draining works the same way with the nearest visible bug. So a bug can't eat or drain things within reach (`eat_range`) that it doesn't see:
- if its vision range is shorter than its reach (vision range is `100 × |vision gene|`, reach is `20 × size`);
- if the food is outside its vision arc (e.g. behind it), even when touching;
- if a large food item's edge is within vision but its center isn't (vision compares the distance to the center, eating also counts the food's radius).

This predates the Resources feature, so it wasn't changed there.

**Possible fix:** eating and draining search for the nearest edible food (or bug) within reach, in any direction, independent of vision. Vision keeps driving the brain's inputs and steering. Consequences to consider:
- one more (small radius) search per bug per step;
- vision genes no longer gate eating, so blind "filter feeders" may become viable, which changes selection pressure;
- the brain isn't told about food it eats without seeing it.
