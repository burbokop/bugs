//! The physics step: motion, collisions of bugs and food.
//!
//! Every bug and every awake food item is a "mover". Pairs of movers are found by sweep and
//! prune along x, pairs of a mover and sleeping food by looking up food chunks around the mover.
//! Sleeping food is never checked against other sleeping food: it doesn't move, and whatever
//! moves it (a collision, being placed) wakes it up for at least one step.

use std::{cell::RefCell, collections::BTreeSet, rc::Rc};

use super::{AttractionFalloff, Environment, Food};
use crate::{
    bug::{Bug, DrainLink},
    chunk::{Index, RawChunkIndex},
    math::NoNeg,
    physics,
    shape::{point_separation, separation, RoundedPolygon, V2},
    utils::Float,
};

enum Obj<T> {
    Bug(Rc<RefCell<Bug<T>>>),
    Food(Index),
}

struct Mover<T> {
    obj: Obj<T>,
    /// Velocity change of a food mover not yet written to the food (attraction adds up here
    /// rather than looking the food up for every pair).
    dv: V2,
    /// Collision shape in world coordinates.
    shape: RoundedPolygon,
    center: V2,
    /// Radius around `center` within which it touches something.
    contact: Float,
    /// Food: attracts other food within `bound`.
    attracts: bool,
    /// Radius around `center` containing the whole hit box (and for food, the attraction
    /// range).
    bound: Float,
    inv_mass: Float,
    /// How much larger the hit box is than the collision shape (in rounding radius).
    hit_margin: Float,
    /// Unique among all objects (bug and food ids are tagged).
    key: u64,
}

/// What merging and attraction need of a food item, read with a single lookup.
#[derive(Clone, Copy)]
struct FoodState {
    radius: Float,
    center: V2,
    amount: NoNeg<Float>,
    mass: Float,
    id: usize,
}

impl FoodState {
    fn of(food: &Food) -> Self {
        Self {
            radius: food.radius().unwrap(),
            center: food.position.into(),
            amount: food.amount,
            mass: food.mass(),
            id: food.id,
        }
    }
}

#[derive(Clone, Copy)]
enum Side {
    Mover(usize),
    /// Sleeping food.
    Food(Index),
}

fn bug_key(id: usize) -> u64 {
    (id as u64) << 1
}

fn food_key(id: usize) -> u64 {
    ((id as u64) << 1) | 1
}

/// Direction to separate two objects at the same position: pseudo random but deterministic,
/// so twins born at the same spot spread out in different directions.
fn fallback_normal(a: u64, b: u64) -> V2 {
    let h = (a.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ b).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    let angle = (h >> 11) as Float / (1u64 << 53) as Float * crate::utils::float_consts::TAU;
    V2::new(angle.cos(), angle.sin())
}

/// State of one side of a contact.
struct Part {
    shape: RoundedPolygon,
    hit_margin: Float,
    velocity: V2,
    inv_mass: Float,
    key: u64,
}

/// What the physics pass needs about the bugs, prepared when each bug is visited for its
/// decisions (see [`BugMovers::push`]).
pub(super) struct BugMovers<T> {
    movers: Vec<Mover<T>>,
    /// Chunk each bug is stored in (of its position before it moved).
    stored_in: Vec<RawChunkIndex>,
}

impl<T> BugMovers<T> {
    pub(super) fn with_capacity(n: usize) -> Self {
        Self {
            movers: Vec::with_capacity(n),
            stored_in: Vec::with_capacity(n),
        }
    }

    /// Moves `bug` (if `dt` is given) and prepares its part of the physics pass. `stored_in`
    /// is the chunk it is stored in.
    pub(super) fn push(
        &mut self,
        rc: &Rc<RefCell<Bug<T>>>,
        bug: &mut Bug<T>,
        dt: Option<Float>,
        stored_in: RawChunkIndex,
    ) {
        let mass = match dt {
            Some(dt) => bug.integrate(dt),
            None => bug.mass(),
        };
        let local = bug.local_hit_shape();
        let center: V2 = bug.position().into();
        let heading = bug.heading();
        self.movers.push(Mover {
            obj: Obj::Bug(rc.clone()),
            dv: V2::ZERO,
            shape: local
                .with_radius(local.radius - bug.collision_margin())
                .transformed(center, heading.x, heading.y),
            center,
            contact: bug.bounding_radius(),
            attracts: false,
            bound: bug.bounding_radius(),
            inv_mass: 1. / mass,
            hit_margin: bug.collision_margin(),
            key: bug_key(bug.id()),
        });
        self.stored_in.push(stored_in);
    }
}

/// Bug touching a bug that drains it, with the depth of the hit box overlap.
#[derive(Clone, Copy)]
struct DrainContact {
    target: usize,
    depth: Float,
}

impl<T> Environment<T> {
    /// Moves every object for `dt` seconds and resolves collisions (moving the bugs here too).
    pub(super) fn proceed_physics(&mut self, dt: Float) {
        let mut bug_movers = BugMovers::with_capacity(self.bugs.len());
        for rc in self.bugs.iter() {
            let mut bug = rc.borrow_mut();
            let stored_in = super::BugsChunkedVec::<T>::key_of(bug.position());
            bug_movers.push(rc, &mut bug, Some(dt), stored_in);
        }
        self.proceed_physics_with(dt, bug_movers, vec![]);
    }

    /// Moves food for `dt` seconds and resolves collisions. Bugs have already moved
    /// (`bug_movers`), except `newborns`, which were just placed.
    pub(super) fn proceed_physics_with(
        &mut self,
        dt: Float,
        mut bug_movers: BugMovers<T>,
        newborns: Vec<Rc<RefCell<Bug<T>>>>,
    ) {
        for rc in &newborns {
            let mut bug = rc.borrow_mut();
            let key = super::BugsChunkedVec::<T>::key_of(bug.position());
            bug_movers.push(rc, &mut bug, None, key);
        }
        let BugMovers {
            mut movers,
            stored_in,
        } = bug_movers;
        let bug_count = movers.len();

        // awake food glides
        let mut food_chunks = std::mem::take(&mut self.awake_food_chunks);
        for key in food_chunks.clone() {
            if let Some(items) = self.food.chunk_mut(key) {
                for food in items.iter_mut().filter(|f| f.awake) {
                    food.integrate(dt);
                }
            }
            self.food.rechunk_where(
                key,
                |f| f.awake,
                |k| {
                    food_chunks.insert(k);
                },
            );
        }
        self.collect_food_movers(&food_chunks, &mut movers);
        let pairs = self.find_pairs(&movers);
        let mut drains = vec![None; bug_count];
        for (a, b) in pairs {
            self.resolve(&mut movers, a, b, dt, &mut drains, &mut food_chunks);
        }
        for i in bug_count..movers.len() {
            self.flush_velocity(&mut movers, Side::Mover(i));
        }
        self.drain(&movers, &drains, dt);
        // food merged into other food
        for key in &food_chunks {
            self.food.retain_in_chunk(*key, |f| !f.is_empty());
        }

        // food pushed by collisions may have left its chunk (pushed food is awake)
        for key in food_chunks.clone() {
            self.food.rechunk_where(
                key,
                |f| f.awake,
                |k| {
                    food_chunks.insert(k);
                },
            );
        }
        // bugs which left their chunk (only they are looked up)
        for (i, from) in stored_in.into_iter().enumerate() {
            let to = super::BugsChunkedVec::<T>::key_of(movers[i].center.into());
            if to != from {
                let Obj::Bug(rc) = &movers[i].obj else {
                    unreachable!("bugs come first");
                };
                let moved = self.bugs.relocate(from, to, |b| Rc::ptr_eq(b.bug(), rc));
                debug_assert!(moved);
            }
        }
        // collisions moved bugs: the copies of their positions follow
        for (_, bugs) in self.bugs.chunks() {
            for b in bugs {
                b.sync_position(b.borrow().position());
            }
        }

        // slow food falls asleep, unless it was touched: it may now overlap other sleeping food,
        // or it is being pulled and gathers speed over several steps
        self.awake_food_count = 0;
        for key in food_chunks {
            let mut any_awake = false;
            if let Some(items) = self.food.chunk_mut(key) {
                for food in items.iter_mut().filter(|f| f.awake) {
                    let touched = std::mem::take(&mut food.touched);
                    if !touched
                        && food.velocity.len_sqr() < physics::SLEEP_SPEED * physics::SLEEP_SPEED
                    {
                        food.velocity = V2::ZERO;
                        food.awake = false;
                    }
                    any_awake |= food.awake;
                    self.awake_food_count += food.awake as usize;
                }
            }
            if any_awake {
                self.awake_food_chunks.insert(key);
            }
        }

        if self.iteration % 256 == 0 {
            // extents only grow between refreshes
            self.refresh_food_index();
        }
    }

    fn collect_food_movers(
        &self,
        food_chunks: &BTreeSet<RawChunkIndex>,
        movers: &mut Vec<Mover<T>>,
    ) {
        for key in food_chunks {
            let Some(items) = self.food.chunk(*key) else {
                continue;
            };
            for (item_index, food) in items.iter().enumerate().filter(|(_, f)| f.awake) {
                let center: V2 = food.position.into();
                movers.push(Mover {
                    obj: Obj::Food(Index {
                        chunk_index: *key,
                        item_index,
                    }),
                    dv: V2::ZERO,
                    shape: RoundedPolygon::circle(center, food.radius().unwrap()),
                    center,
                    contact: food.radius().unwrap(),
                    attracts: true,
                    // food attracts food within a fraction of the average radius
                    bound: food.radius().unwrap() * (1. + 0.5 * self.rules.food_attraction_range),
                    inv_mass: 1. / food.mass(),
                    hit_margin: 0.,
                    key: food_key(food.id),
                });
            }
        }
    }

    /// Pairs whose bounding circles may overlap.
    fn find_pairs(&self, movers: &[Mover<T>]) -> Vec<(Side, Side)> {
        let mut pairs = Vec::new();

        // movers with movers: sweep and prune along x
        let mut order: Vec<usize> = (0..movers.len()).collect();
        order.sort_by(|a, b| {
            let (a, b) = (&movers[*a], &movers[*b]);
            (a.center.x - a.bound).total_cmp(&(b.center.x - b.bound))
        });
        for (n, &i) in order.iter().enumerate() {
            let a = &movers[i];
            let max_x = a.center.x + a.bound;
            for &j in &order[n + 1..] {
                let b = &movers[j];
                if b.center.x - b.bound > max_x {
                    break;
                }
                // attraction acts between food only: anything else just touches
                let reach = if a.attracts && b.attracts {
                    a.bound + b.bound
                } else {
                    a.contact + b.contact
                };
                if (a.center - b.center).len_sqr() <= reach * reach {
                    pairs.push((Side::Mover(i), Side::Mover(j)));
                }
            }
        }

        // movers with sleeping food around them
        let grow = 1. + 0.5 * self.rules.food_attraction_range;
        for (i, m) in movers.iter().enumerate() {
            let is_bug = matches!(m.obj, Obj::Bug(_));
            // food attracts food within a fraction of their average radius: it reaches further in
            // proportion to its radius, so the search widens by the extents of food around
            let (r, scale) = (m.bound, if is_bug { 1. } else { grow });
            self.food.for_each_in_rect_scaled(
                (m.center.x - r, m.center.y - r).into(),
                (m.center.x + r, m.center.y + r).into(),
                scale,
                |index, food| {
                    if food.awake {
                        return;
                    }
                    let radius = food.radius().unwrap();
                    let reach = m.bound + radius * scale;
                    let center = V2::from(food.position);
                    if (m.center - center).len_sqr() > reach * reach {
                        return;
                    }
                    // a bug and food only interact if the food touches its hit box (most food
                    // near a bug doesn't): checking here spares resolving them
                    if is_bug
                        && point_separation(&m.shape, center, V2::new(1., 0.))
                            .distance(m.shape.radius + m.hit_margin, radius)
                            > 0.
                    {
                        return;
                    }
                    pairs.push((Side::Mover(i), Side::Food(index)));
                },
            );
        }
        pairs
    }

    fn part(&self, movers: &[Mover<T>], side: Side) -> Part {
        match side {
            Side::Mover(i) => {
                let m = &movers[i];
                let velocity = match &m.obj {
                    Obj::Bug(rc) => rc.borrow().velocity(),
                    Obj::Food(index) => self.food[*index].velocity + m.dv,
                };
                Part {
                    shape: m.shape,
                    hit_margin: m.hit_margin,
                    velocity,
                    inv_mass: m.inv_mass,
                    key: m.key,
                }
            }
            Side::Food(index) => {
                let food = &self.food[index];
                Part {
                    shape: RoundedPolygon::circle(food.position.into(), food.radius().unwrap()),
                    hit_margin: 0.,
                    velocity: food.velocity,
                    inv_mass: 1. / food.mass(),
                    key: food_key(food.id),
                }
            }
        }
    }

    /// Moves `side` by `offset` and changes its velocity by `dv`.
    fn apply(
        &mut self,
        movers: &mut [Mover<T>],
        side: Side,
        offset: V2,
        dv: V2,
        woken: &mut BTreeSet<RawChunkIndex>,
    ) {
        let (food_index, moving) = match side {
            Side::Mover(i) => {
                let m = &mut movers[i];
                if offset == V2::ZERO && matches!(m.obj, Obj::Food(_)) {
                    // written to the food once, after all pairs
                    m.dv += dv;
                    return;
                }
                m.center += offset;
                m.shape = m.shape.transformed(offset, 1., 0.);
                match &m.obj {
                    Obj::Bug(rc) => {
                        let mut bug = rc.borrow_mut();
                        bug.shift(offset);
                        bug.push(dv);
                        return;
                    }
                    Obj::Food(index) => (*index, true),
                }
            }
            Side::Food(index) => (index, false),
        };
        let food = &mut self.food[food_index];
        food.position = (V2::from(food.position) + offset).into();
        food.velocity += dv;
        food.awake = true;
        food.touched = true;
        if !moving {
            // awake food comes from the chunks already in `woken`
            woken.insert(food_index.chunk_index);
        }
    }

    /// Pushes the two sides apart if their collision shapes overlap. Each one is moved and
    /// accelerated along the escape vector in proportion to the other one's mass.
    fn resolve(
        &mut self,
        movers: &mut [Mover<T>],
        a: Side,
        b: Side,
        dt: Float,
        drains: &mut [Option<DrainContact>],
        woken: &mut BTreeSet<RawChunkIndex>,
    ) {
        let (fa, fb) = (self.food_index(movers, a), self.food_index(movers, b));
        // each food item is looked up once (a lookup costs a hash of its chunk)
        let (food_a, food_b) = (fa.map(|i| &self.food[i]), fb.map(|i| &self.food[i]));
        if food_a.is_some_and(Food::is_empty) || food_b.is_some_and(Food::is_empty) {
            // merged into another item during this step
            return;
        }
        if let (Some(x), Some(y), Some(fa), Some(fb)) = (food_a, food_b, fa, fb) {
            if x.resource == y.resource {
                let (x, y) = (FoodState::of(x), FoodState::of(y));
                self.merge_or_attract(movers, (a, fa, x), (b, fb, y), dt, woken);
                return;
            }
        }

        let pa = self.part(movers, a);
        let pb = self.part(movers, b);
        let sep = separation(&pa.shape, &pb.shape, fallback_normal(pa.key, pb.key));

        // hit boxes touch: eating and draining
        let hit_depth = -sep.distance(
            pa.shape.radius + pa.hit_margin,
            pb.shape.radius + pb.hit_margin,
        );
        if hit_depth > 0. && self.touch(movers, a, b, hit_depth, drains, woken) {
            return;
        }

        let depth = -sep.distance(pa.shape.radius, pb.shape.radius);
        let inv_mass = pa.inv_mass + pb.inv_mass;
        if depth <= physics::SLOP || inv_mass <= 0. {
            return;
        }
        let n = sep.normal;
        // aims below the slop, so the overlap gets within it in a few steps
        let correction =
            n * ((depth - physics::SLOP * 0.5) * physics::POSITION_CORRECTION / inv_mass);
        let approach = (pb.velocity - pa.velocity).dot(n);
        let impulse = if approach < 0. {
            n * (-(1. + physics::RESTITUTION) * approach / inv_mass)
        } else {
            V2::ZERO
        };
        self.apply(
            movers,
            a,
            -(correction * pa.inv_mass),
            -(impulse * pa.inv_mass),
            woken,
        );
        self.apply(
            movers,
            b,
            correction * pb.inv_mass,
            impulse * pb.inv_mass,
            woken,
        );
    }

    /// The food item of `side`, if it is food.
    /// Writes the pending velocity change of a food mover to the food.
    fn flush_velocity(&mut self, movers: &mut [Mover<T>], side: Side) {
        if let Side::Mover(i) = side {
            let m = &mut movers[i];
            if let (Obj::Food(index), false) = (&m.obj, m.dv == V2::ZERO) {
                let food = &mut self.food[*index];
                food.velocity += std::mem::replace(&mut m.dv, V2::ZERO);
                food.touched = true;
            }
        }
    }

    fn food_index(&self, movers: &[Mover<T>], side: Side) -> Option<Index> {
        match side {
            Side::Mover(i) => match movers[i].obj {
                Obj::Food(index) => Some(index),
                Obj::Bug(_) => None,
            },
            Side::Food(index) => Some(index),
        }
    }

    /// Food of the same resource merges when touching and attracts when close.
    fn merge_or_attract(
        &mut self,
        movers: &mut [Mover<T>],
        (a, fa, food_a): (Side, Index, FoodState),
        (b, fb, food_b): (Side, Index, FoodState),
        dt: Float,
        woken: &mut BTreeSet<RawChunkIndex>,
    ) {
        let (ra, rb) = (food_a.radius, food_b.radius);
        let delta = food_b.center - food_a.center;
        let gap = delta.len() - ra - rb;
        if gap <= 0. {
            for side in [a, b] {
                self.flush_velocity(movers, side);
            }
            // the heavier one absorbs the other one
            let ((keep, keep_side), (gone, gone_side)) = if food_a.amount >= food_b.amount {
                ((fa, a), (fb, b))
            } else {
                ((fb, b), (fa, a))
            };
            let other = &mut self.food[gone];
            let (amount, position, velocity, emitter) = (
                other.amount,
                V2::from(other.position),
                other.velocity,
                other.emitter,
            );
            other.set_amount(crate::math::noneg_float(0.));
            woken.insert(gone.chunk_index);

            let food = &mut self.food[keep];
            let (m0, m1) = (food.amount.unwrap(), amount.unwrap());
            let total = m0 + m1;
            if total > 0. {
                food.position =
                    ((V2::from(food.position) * m0 + position * m1) * (1. / total)).into();
                food.velocity = (food.velocity * m0 + velocity * m1) * (1. / total);
            }
            if food.emitter != emitter {
                food.emitter = None;
            }
            food.set_amount(food.amount + amount);
            // it grew, so it may overlap its neighbours now
            food.awake = true;
            food.touched = true;
            let radius = food.radius().unwrap();
            let (center, collision_radius, mass) =
                (V2::from(food.position), food.radius().unwrap(), food.mass());
            self.food.grow_extent(keep.chunk_index, radius);
            woken.insert(keep.chunk_index);
            for (side, alive) in [(keep_side, true), (gone_side, false)] {
                if let Side::Mover(i) = side {
                    let m = &mut movers[i];
                    if alive {
                        m.center = center;
                        m.shape = RoundedPolygon::circle(center, collision_radius);
                        m.inv_mass = 1. / mass;
                    }
                }
            }
        } else if gap < self.rules.food_attraction_range * (ra + rb) * 0.5 {
            // a small pull towards each other, so close items are likely to merge
            let n = delta.normalized_or(fallback_normal(food_key(food_a.id), food_key(food_b.id)));
            let (ma, mb) = (food_a.mass, food_b.mass);
            // equal and opposite forces proportional to the lighter mass, full strength at
            // contact
            let falloff = match self.rules.food_attraction_falloff {
                AttractionFalloff::InverseSquare => {
                    let contact = (ra + rb) / (ra + rb + gap);
                    contact * contact
                }
                AttractionFalloff::Constant => 1.,
            };
            let force = physics::FOOD_ATTRACTION * falloff * ma.min(mb) * dt;
            self.apply(movers, a, V2::ZERO, n * (force / ma), woken);
            self.apply(movers, b, V2::ZERO, -(n * (force / mb)), woken);
        }
    }

    /// Hit boxes of `a` and `b` overlap by `depth`: a bug eats touched food and remembers the
    /// deepest touched bug to drain. Returns true if the food is gone (completely eaten).
    fn touch(
        &mut self,
        movers: &[Mover<T>],
        a: Side,
        b: Side,
        depth: Float,
        drains: &mut [Option<DrainContact>],
        woken: &mut BTreeSet<RawChunkIndex>,
    ) -> bool {
        let bug_of = |side: Side| match side {
            Side::Mover(i) => match &movers[i].obj {
                Obj::Bug(rc) => Some((i, rc.clone())),
                Obj::Food(_) => None,
            },
            Side::Food(_) => None,
        };
        match (bug_of(a), bug_of(b)) {
            (Some((i, _)), Some((j, _))) => {
                // bug movers come first, so their indices are the indices in `drains`
                for (drainer, target) in [(i, j), (j, i)] {
                    if drains[drainer].is_none_or(|c| c.depth < depth) {
                        drains[drainer] = Some(DrainContact { target, depth });
                    }
                }
                false
            }
            (Some((_, bug)), None) | (None, Some((_, bug))) => {
                let food_side = if bug_of(a).is_some() { b } else { a };
                let Some(index) = self.food_index(movers, food_side) else {
                    return false;
                };
                let mut bug = bug.borrow_mut();
                let food = &mut self.food[index];
                if bug.is_hungry_for(food) && bug.eat(food) {
                    // removed with merged food at the end of the pass
                    woken.insert(index.chunk_index);
                    return true;
                }
                false
            }
            (None, None) => false,
        }
    }

    /// Every bug with a drain budget drains the bug it touches deepest.
    fn drain(&mut self, movers: &[Mover<T>], drains: &[Option<DrainContact>], dt: Float) {
        for (i, contact) in drains.iter().enumerate() {
            let Some(contact) = contact else {
                continue;
            };
            let (Obj::Bug(drainer), Obj::Bug(target)) =
                (&movers[i].obj, &movers[contact.target].obj)
            else {
                continue;
            };
            let amount = drainer.borrow().drain_budget();
            if amount == crate::math::noneg_float(0.) {
                continue;
            }
            let mut target = target.borrow_mut();
            let taken = target.get_drained(amount);
            drainer.borrow_mut().set_drain_link(DrainLink {
                target_id: target.id(),
                target_position: target.position(),
                rate: taken.unwrap() / dt,
            });
        }
    }
}
