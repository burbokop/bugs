use bugs_lib::utils::float_consts::PI;
use std::{
    hint::black_box,
    ops::AddAssign,
    time::{Duration, SystemTime},
};

use bugs_lib::{
    env_presets,
    environment::{
        benchmark_internals, BugCreateInfo, Environment, FoodCreateInfo, Rules, SeededEnvironment,
    },
    math::{noneg_float, Angle},
    resources::Resource,
    time_point::{StaticTimePoint, TimePoint},
};
use chromosome::Chromosome;
use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use rand::Rng as _;
use rand_pcg::Pcg64;
use rand_seeder::Seeder;

#[derive(Clone)]
struct FakeTime(SystemTime);

impl TimePoint for FakeTime {
    fn duration_since(&self, other: &Self) -> Duration {
        self.0.duration_since(other.0).unwrap()
    }
}

impl Default for FakeTime {
    fn default() -> Self {
        Self(std::time::UNIX_EPOCH)
    }
}

impl AddAssign<Duration> for FakeTime {
    fn add_assign(&mut self, rhs: Duration) {
        self.0 += rhs
    }
}

fn find_nearest_food(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xff]).into_rng();
    let the_beginning_of_times = FakeTime::default();
    {
        let environment = Environment::new(
            the_beginning_of_times.clone(),
            FoodCreateInfo::generate_vec(&mut rng, -50. ..50., -50. ..50., 0. ..1., 1024),
            vec![],
            vec![BugCreateInfo {
                chromosome: Chromosome::new_random(bugs_lib::genome::LEN, 1. ..1.01, &mut rng),
                position: (0., 0.).into(),
                rotation: Angle::from_radians(rng.random_range(0. ..(PI * 2.))),
            }],
        );

        let bug = environment.bugs().next().unwrap();

        c.bench_function("find_nearest_food (small)", |b| {
            b.iter(|| black_box(bug.find_nearest_food_in_vision_arc(&environment)))
        });
    }
    {
        let environment = Environment::new(
            the_beginning_of_times.clone(),
            FoodCreateInfo::generate_vec(&mut rng, -50. ..50., -50. ..50., 0. ..1., 16384),
            vec![],
            vec![BugCreateInfo {
                chromosome: Chromosome::new_random(bugs_lib::genome::LEN, 1. ..1.01, &mut rng),
                position: (0., 0.).into(),
                rotation: Angle::from_radians(rng.random_range(0. ..(PI * 2.))),
            }],
        );

        let bug = environment.bugs().next().unwrap();

        c.bench_function("find_nearest_food (big)", |b| {
            b.iter(|| black_box(bug.find_nearest_food_in_vision_arc(&environment)))
        });
    }
    {
        let environment = Environment::new(
            the_beginning_of_times.clone(),
            FoodCreateInfo::generate_vec(
                &mut rng,
                -10000. ..10000.,
                -10000. ..10000.,
                0. ..1.,
                16384,
            ),
            vec![],
            vec![BugCreateInfo {
                chromosome: Chromosome::new_random(bugs_lib::genome::LEN, 1. ..1.01, &mut rng),
                position: (0., 0.).into(),
                rotation: Angle::from_radians(rng.random_range(0. ..(PI * 2.))),
            }],
        );

        let bug = environment.bugs().next().unwrap();

        c.bench_function("find_nearest_food (big, far)", |b| {
            b.iter(|| black_box(bug.find_nearest_food_in_vision_arc(&environment)))
        });
    }
}

fn find_nearest_bug(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xff]).into_rng();
    let the_beginning_of_times = FakeTime::default();

    {
        let environment = Environment::new(
            the_beginning_of_times.clone(),
            vec![],
            vec![],
            BugCreateInfo::generate_vec(
                &mut rng,
                1. ..1.01,
                -50. ..50.,
                -50. ..50.,
                0. ..(PI * 2.),
                1024,
            ),
        );

        let bug = environment.bugs().next().unwrap();

        c.bench_function("find_nearest_bug (small)", |b| {
            b.iter(|| black_box(bug.find_nearest_bug_in_vision_arc(&environment)))
        });
    }
    {
        let environment = Environment::new(
            the_beginning_of_times.clone(),
            vec![],
            vec![],
            BugCreateInfo::generate_vec(
                &mut rng,
                1. ..1.01,
                -50. ..50.,
                -50. ..50.,
                0. ..(PI * 2.),
                16384,
            ),
        );

        let bug = environment.bugs().next().unwrap();

        c.bench_function("find_nearest_bug (big)", |b| {
            b.iter(|| black_box(bug.find_nearest_bug_in_vision_arc(&environment)))
        });
    }
    {
        let environment = Environment::new(
            the_beginning_of_times.clone(),
            vec![],
            vec![],
            BugCreateInfo::generate_vec(
                &mut rng,
                1. ..1.01,
                -10000. ..10000.,
                -10000. ..10000.,
                0. ..(PI * 2.),
                16384,
            ),
        );

        let bug = environment.bugs().next().unwrap();

        c.bench_function("find_nearest_bug (big, far)", |b| {
            b.iter(|| black_box(bug.find_nearest_bug_in_vision_arc(&environment)))
        });
    }
}

/// Food of random resources and a bug that eats only some of them, so the "can eat" filter
/// of the nearest food search matters.
fn find_nearest_food_mixed(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xfe]).into_rng();
    let food: Vec<FoodCreateInfo> = (0..16384)
        .map(|_| FoodCreateInfo {
            position: (rng.random_range(-50. ..50.), rng.random_range(-50. ..50.)).into(),
            resource: Resource::ALL[rng.random_range(0..Resource::COUNT)],
            amount: noneg_float(rng.random_range(0.1..1.)),
            emitter: None,
        })
        .collect();
    let mut chromosome = Chromosome::new_random(bugs_lib::genome::LEN, 1. ..1.01, &mut rng);
    // eats only acetate and ammonia
    for r in Resource::ALL {
        chromosome.genes[bugs_lib::genome::body::consumption(r)] =
            if matches!(r, Resource::Acetate | Resource::Ammonia) {
                1.
            } else {
                -1.
            };
    }
    let environment = Environment::new(
        FakeTime::default(),
        food,
        vec![],
        vec![BugCreateInfo {
            chromosome,
            position: (0., 0.).into(),
            rotation: Angle::from_radians(0.),
        }],
    );
    let bug = environment.bugs().next().unwrap();
    c.bench_function("find_nearest_food (big, mixed diet)", |b| {
        b.iter(|| black_box(bug.find_nearest_food_in_vision_arc(&environment)))
    });
}

fn brain_forward(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xfd]).into_rng();
    let environment = Environment::new(
        FakeTime::default(),
        vec![],
        vec![],
        vec![BugCreateInfo {
            chromosome: Chromosome::new_random(bugs_lib::genome::LEN, -1. ..1., &mut rng),
            position: (0., 0.).into(),
            rotation: Angle::from_radians(0.),
        }],
    );
    let bug = environment.bugs().next().unwrap();
    let input: [bugs_lib::utils::Float; bugs_lib::brain::INPUT_SIZE] =
        std::array::from_fn(|_| rng.random_range(-1. ..1.));
    c.bench_function("brain_forward", |b| {
        b.iter(|| black_box(benchmark_internals::brain_forward(&bug, black_box(&input))))
    });
}

/// The nearest food and nearest bug searches of every bug of an evolved world, as in a step
/// (the dedicated search benchmarks above use much denser, artificial layouts).
fn nearest_searches_world(c: &mut Criterion) {
    let mut env = env_presets::less_food_further_from_center(StaticTimePoint::default(), [7; 32]);
    // ~20 simulated minutes (as in `environment_step`): ~190 bugs, lots of food
    for _ in 0..(30 * 60 * 20) {
        env.proceed(Duration::from_millis(1000 / 30));
    }
    let bugs = env.bugs_count();
    c.bench_function(
        &format!("nearest searches of all bugs ({bugs} bugs)"),
        |b| b.iter(|| black_box(benchmark_internals::nearest_searches_of_all_bugs(&env))),
    );
}

/// Whole simulation steps of a world with a mid sized population. Every measurement starts from
/// the same snapshot, so the world doesn't drift between iterations.
fn environment_step(c: &mut Criterion) {
    let mut env = env_presets::less_food_further_from_center(StaticTimePoint::default(), [7; 32]);
    // ~20 simulated minutes: ~200 bugs, lots of food
    for _ in 0..(30 * 60 * 20) {
        env.proceed(Duration::from_millis(1000 / 30));
    }
    let snapshot = serde_json::to_string(&env).unwrap();
    let bugs = env.bugs_count();
    c.bench_function(&format!("environment 30 steps ({bugs} bugs)"), |b| {
        b.iter_batched_ref(
            || serde_json::from_str::<SeededEnvironment<StaticTimePoint>>(&snapshot).unwrap(),
            |env| {
                for _ in 0..30 {
                    env.proceed(Duration::from_millis(1000 / 30));
                }
            },
            BatchSize::LargeInput,
        )
    });
}

/// Steps of a fixed world (no evolution before the measurement), so versions with different
/// dynamics are compared on the same bugs and food.
fn fixed_world_step(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xfc]).into_rng();
    let food = FoodCreateInfo::generate_vec(&mut rng, -400. ..400., -400. ..400., 0. ..1., 16384);
    let bugs = BugCreateInfo::generate_vec(
        &mut rng,
        -1. ..1.,
        -400. ..400.,
        -400. ..400.,
        0. ..(PI * 2.),
        400,
    );
    let mut environment = Environment::new(StaticTimePoint::default(), food, vec![], bugs);
    // let the initial overlaps merge and settle, so steps measure a steady state
    let mut warm_up: Pcg64 = Seeder::from(&[0xfa]).into_rng();
    for _ in 0..150 {
        environment.proceed(Duration::from_millis(1000 / 30), &mut warm_up);
    }
    let snapshot = serde_json::to_string(&environment).unwrap();
    c.bench_function("fixed world 30 steps (400 bugs)", |b| {
        b.iter_batched_ref(
            || {
                (
                    serde_json::from_str::<Environment<StaticTimePoint>>(&snapshot).unwrap(),
                    Seeder::from(&[0xfb]).into_rng::<Pcg64>(),
                )
            },
            |(env, rng)| {
                for _ in 0..30 {
                    env.proceed(Duration::from_millis(1000 / 30), rng);
                }
            },
            BatchSize::LargeInput,
        )
    });
}

/// A bug in dense food with one giant food item further away: the search must not visit many
/// more chunks because of the giant (it widens searches by its radius).
fn find_nearest_food_giant(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xfa]).into_rng();
    let mut food =
        FoodCreateInfo::generate_vec(&mut rng, -400. ..400., -400. ..400., 0. ..1., 16384);
    // radius 135, like the largest blob of a long circle preset run
    food.push(FoodCreateInfo::hydrocarbon(
        (300., 300.).into(),
        noneg_float(PI * 27. * 27.),
    ));
    let environment = Environment::new(
        FakeTime::default(),
        food,
        vec![],
        vec![BugCreateInfo {
            chromosome: Chromosome::new_random(bugs_lib::genome::LEN, 1. ..1.01, &mut rng),
            position: (0., 0.).into(),
            rotation: Angle::from_radians(0.),
        }],
    );
    let bug = environment.bugs().next().unwrap();
    c.bench_function("find_nearest_food (dense, one giant)", |b| {
        b.iter(|| black_box(bug.find_nearest_food_in_vision_arc(&environment)))
    });
}

/// A bug seeing very far (vision range ~2600) in a sparse world with nothing edible in sight.
fn find_nearest_food_long_sight(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xf9]).into_rng();
    let mut chromosome = Chromosome::new_random(bugs_lib::genome::LEN, 1. ..1.01, &mut rng);
    chromosome.genes[bugs_lib::genome::body::VISION_RANGE] = 26.;
    let environment = Environment::new(
        FakeTime::default(),
        FoodCreateInfo::generate_vec(&mut rng, -20000. ..20000., -20000. ..20000., 0. ..1., 16384)
            .into_iter()
            .filter(|f| (f.position - (0., 0.).into()).len() > 3000.)
            .collect(),
        vec![],
        vec![BugCreateInfo {
            chromosome,
            position: (0., 0.).into(),
            rotation: Angle::from_radians(0.),
        }],
    );
    let bug = environment.bugs().next().unwrap();
    assert!(bug.vision_range().unwrap() > 2500.);
    c.bench_function("find_nearest_food (sparse, long sight)", |b| {
        b.iter(|| black_box(bug.find_nearest_food_in_vision_arc(&environment)))
    });
}

/// Iterating all bugs of a world where they are spread over many chunks.
fn iterate_bugs(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xf8]).into_rng();
    let environment = Environment::new(
        FakeTime::default(),
        vec![],
        vec![],
        BugCreateInfo::generate_vec(
            &mut rng,
            -1. ..1.,
            -8000. ..8000.,
            -8000. ..8000.,
            0. ..(PI * 2.),
            2000,
        ),
    );
    c.bench_function("iterate bugs (2000 bugs, spread)", |b| {
        b.iter(|| black_box(environment.bugs().count()))
    });
}

/// Food where 98.4% of the items are of a resource the bug doesn't eat, like acetate pellets in a
/// young nested rects world (founders can't eat acetate): most chunks hold only inedible food.
fn find_nearest_food_mostly_inedible(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xf7]).into_rng();
    let food: Vec<FoodCreateInfo> = (0..16384)
        .map(|_| FoodCreateInfo {
            position: (
                rng.random_range(-1000. ..1000.),
                rng.random_range(-1000. ..1000.),
            )
                .into(),
            resource: if rng.random_bool(0.016) {
                Resource::Hydrocarbon
            } else {
                Resource::Acetate
            },
            amount: noneg_float(rng.random_range(0.1..1.)),
            emitter: None,
        })
        .collect();
    let mut chromosome = Chromosome::new_random(bugs_lib::genome::LEN, 1. ..1.01, &mut rng);
    chromosome.genes[bugs_lib::genome::body::consumption(Resource::Acetate)] = -1.;
    let environment = Environment::new(
        FakeTime::default(),
        food,
        vec![],
        vec![BugCreateInfo {
            chromosome,
            position: (0., 0.).into(),
            rotation: Angle::from_radians(0.),
        }],
    );
    let bug = environment.bugs().next().unwrap();
    c.bench_function("find_nearest_food (mostly inedible)", |b| {
        b.iter(|| black_box(bug.find_nearest_food_in_vision_arc(&environment)))
    });
}

/// The physics pass alone, in the fixed world after warming up.
fn physics_pass(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xfc]).into_rng();
    let food = FoodCreateInfo::generate_vec(&mut rng, -400. ..400., -400. ..400., 0. ..1., 16384);
    let bugs = BugCreateInfo::generate_vec(
        &mut rng,
        -1. ..1.,
        -400. ..400.,
        -400. ..400.,
        0. ..(PI * 2.),
        400,
    );
    let mut environment = Environment::new(StaticTimePoint::default(), food, vec![], bugs);
    let mut warm_up: Pcg64 = Seeder::from(&[0xfa]).into_rng();
    for _ in 0..150 {
        environment.proceed(Duration::from_millis(1000 / 30), &mut warm_up);
    }
    let snapshot = serde_json::to_string(&environment).unwrap();
    c.bench_function("physics pass x30 (fixed world)", |b| {
        b.iter_batched_ref(
            || serde_json::from_str::<Environment<StaticTimePoint>>(&snapshot).unwrap(),
            |env| {
                for _ in 0..30 {
                    benchmark_internals::proceed_physics(env, 1. / 30.);
                }
            },
            BatchSize::LargeInput,
        )
    });
}

/// The fixed world with a wide food attraction range (8 times the average radius), and some big
/// blobs as in long runs: many items are pulled at once, and awake crumbs look far for resting
/// blobs.
fn physics_pass_wide_attraction(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xf4]).into_rng();
    let mut food =
        FoodCreateInfo::generate_vec(&mut rng, -400. ..400., -400. ..400., 0. ..1., 16384);
    for _ in 0..20 {
        food.push(FoodCreateInfo::hydrocarbon(
            (
                rng.random_range(-400. ..400.),
                rng.random_range(-400. ..400.),
            )
                .into(),
            noneg_float(rng.random_range(50. ..500.)),
        ));
    }
    let bugs = BugCreateInfo::generate_vec(
        &mut rng,
        -1. ..1.,
        -400. ..400.,
        -400. ..400.,
        0. ..(PI * 2.),
        400,
    );
    let mut environment = Environment::new(StaticTimePoint::default(), food, vec![], bugs);
    environment.set_rules(Rules {
        food_attraction_range: 8.,
        ..Default::default()
    });
    let mut warm_up: Pcg64 = Seeder::from(&[0xf3]).into_rng();
    for _ in 0..150 {
        environment.proceed(Duration::from_millis(1000 / 30), &mut warm_up);
    }
    let snapshot = serde_json::to_string(&environment).unwrap();
    c.bench_function("physics pass x30 (wide attraction)", |b| {
        b.iter_batched_ref(
            || serde_json::from_str::<Environment<StaticTimePoint>>(&snapshot).unwrap(),
            |env| {
                for _ in 0..30 {
                    benchmark_internals::proceed_physics(env, 1. / 30.);
                }
            },
            BatchSize::LargeInput,
        )
    });
}

/// Creating a big world from randomly placed food (presets, benchmarks): chunks arrive in
/// random order.
fn create_world(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xf2]).into_rng();
    let food = FoodCreateInfo::generate_vec(
        &mut rng,
        -20000. ..20000.,
        -20000. ..20000.,
        0. ..1.,
        130_000,
    );
    c.bench_function("create world (130 000 food items)", |b| {
        b.iter_batched(
            || food.clone(),
            |food| {
                black_box(Environment::new(
                    StaticTimePoint::default(),
                    food,
                    vec![],
                    vec![],
                ))
            },
            BatchSize::LargeInput,
        )
    });
}

/// A big sparse world, like a long nested rects run: 3000 bugs and 130 000 food items spread
/// over 40 000 × 40 000 (most chunks within reach of a bug are empty).
fn sparse_world() -> Environment<StaticTimePoint> {
    let mut rng: Pcg64 = Seeder::from(&[0xf6]).into_rng();
    let food = FoodCreateInfo::generate_vec(
        &mut rng,
        -20000. ..20000.,
        -20000. ..20000.,
        0. ..1.,
        130_000,
    );
    let bugs = BugCreateInfo::generate_vec(
        &mut rng,
        -1. ..1.,
        -20000. ..20000.,
        -20000. ..20000.,
        0. ..(PI * 2.),
        3000,
    );
    let mut environment = Environment::new(StaticTimePoint::default(), food, vec![], bugs);
    // the initial overlaps settle
    for _ in 0..10 {
        benchmark_internals::proceed_physics(&mut environment, 1. / 30.);
    }
    environment
}

fn sparse_world_benchmarks(c: &mut Criterion) {
    let environment = sparse_world();
    c.bench_function("find_nearest_food x3000 (sparse world)", |b| {
        b.iter(|| {
            for bug in environment.bugs() {
                black_box(bug.find_nearest_food_in_vision_arc(&environment));
            }
        })
    });
    let snapshot = serde_json::to_string(&environment).unwrap();
    c.bench_function("sparse world 10 steps (3000 bugs)", |b| {
        b.iter_batched_ref(
            || {
                (
                    serde_json::from_str::<Environment<StaticTimePoint>>(&snapshot).unwrap(),
                    Seeder::from(&[0xf5]).into_rng::<Pcg64>(),
                )
            },
            |(env, rng)| {
                for _ in 0..10 {
                    env.proceed(Duration::from_millis(1000 / 30), rng);
                }
            },
            BatchSize::LargeInput,
        )
    });
    c.bench_function("physics pass x10 (sparse world)", |b| {
        b.iter_batched_ref(
            || serde_json::from_str::<Environment<StaticTimePoint>>(&snapshot).unwrap(),
            |env| {
                for _ in 0..10 {
                    benchmark_internals::proceed_physics(env, 1. / 30.);
                }
            },
            BatchSize::LargeInput,
        )
    });
}

criterion_group!(
    benches,
    sparse_world_benchmarks,
    find_nearest_food_mostly_inedible,
    physics_pass,
    physics_pass_wide_attraction,
    create_world,
    find_nearest_food_giant,
    find_nearest_food_long_sight,
    iterate_bugs,
    fixed_world_step,
    find_nearest_food,
    find_nearest_food_mixed,
    find_nearest_bug,
    brain_forward,
    environment_step,
    nearest_searches_world,
);
criterion_main!(benches);

// #1
// find_nearest_food (small) time:   [4.7495 µs]
// find_nearest_food (big)   time:   [70.691 µs]

// #2
// find_nearest_food (small) time:   [1.6804 µs]
// find_nearest_food (big)   time:   [24.740 µs]

// #3
// find_nearest_food (small)         [1.7837 µs]
// find_nearest_food (big)           [28.850 µs]
// find_nearest_food (big, far)      [26.800 µs]
// find_nearest_bug  (small)         [4.9104 µs]
// find_nearest_bug  (big)           [127.32 µs]
// find_nearest_bug  (big, far)      [102.88 µs]

// #4 returning dst from `find_nearest_bug`
// find_nearest_food (small)         [1.8035 µs]
// find_nearest_food (big)           [30.688 µs]
// find_nearest_food (big, far)      [28.254 µs]
// find_nearest_bug  (small)         [3.1962 µs]
// find_nearest_bug  (big)           [112.86 µs]
// find_nearest_bug  (big, far)      [99.102 µs]

// #5 chunk system applied to food
// find_nearest_food (small)         [348.60 ns]
// find_nearest_food (big)           [6.3736 µs]
// find_nearest_food (big, far)      [46.268 ns]
// find_nearest_bug (small)          [3.8314 µs]
// find_nearest_bug (big)            [99.788 µs]
// find_nearest_bug (big, far)       [115.90 µs]

// Note: on CPUs with performance and efficiency cores, pin benchmarks to a performance core for
// stable results, e.g. `taskset -c 2 cargo bench -p bugs-lib` (P cores: /sys/devices/cpu_core/cpus).
// The numbers above are from an older machine/version and are not comparable with the ones below.

// #6 resources feature, Core Ultra 7 265K pinned to a P core
// find_nearest_food (small)            [3.44 µs]   (master: 3.24 µs)
// find_nearest_food (big)              [66.0 µs]   (master: 66.6 µs)
// find_nearest_food (big, far)         [111 ns]    (master: 109 ns)
// find_nearest_food (big, mixed diet)  [41.2 µs]   (before diet bit masks: 58.6 µs)
// find_nearest_bug (small)             [2.89 µs]   (master: 3.46 µs)
// find_nearest_bug (big)               [106 µs]    (master: 87.1 µs)
// brain_forward                        [128 ns]
// environment 30 steps (128 bugs)      [5.48 ms]   (before diet bit masks etc.: 6.46 ms)

// #7 simple_neural_net faster forward pass (2b7c0f0), pinned to a P core
// find_nearest_food (big, mixed diet)  [41.3 µs]
// brain_forward                        [70.5 ns]   (before: 128 ns)
// environment 30 steps (128 bugs)      [5.11 ms]   (before: 5.48 ms; 6.46 ms before #6)

// #8 distance checked first in nearest searches, pinned to a P core
// find_nearest_food (small)            [2.43 µs]   (before: 3.48 µs)
// find_nearest_food (big)              [50.1 µs]   (before: 66.5 µs)
// find_nearest_food (big, mixed diet)  [34.7 µs]   (before: 41.3 µs)
// find_nearest_bug (small)             [2.09 µs]   (before: 2.93 µs)
// find_nearest_bug (big)               [97.7 µs]   (before: 104 µs)
// environment 30 steps (128 bugs)      [4.91 ms]   (before: 5.11 ms)

// #9 exact fast paths for angle normalization, shared request buffer, pinned to a P core
// (the benchmark world changed with pellet size and the growth floor: 125 bugs)
// find_nearest_bug (big)               [94.3 µs]   (before: 96.9 µs)
// environment 30 steps (125 bugs)      [5.15 ms]   (before: 5.38 ms)

// #10 Float is f32, brain log on demand, simple_neural_net with input-major weights (67f3ffd),
// pinned to a P core
// brain_forward                        [28.8 ns]   (before the input-major weights: 75.3 ns, f32)
// whole steps of the 3 579 bug world (bugs-simulator load --steps 1000):
//   f64 6.20 ms -> f32 4.85 ms -> brain log on demand 4.72 ms -> input-major weights 4.65 ms
//   (brains of a big world are mostly out of cache, so the faster arithmetic gains little there)

// #11 nearest searches: StoredBug position copies, cheaper chunk traversal (distance test, ring
// keys by index, occupied bits in reach), vision arc test with vectors, pinned to a P core
// find_nearest_bug (big)               [1.80 µs]   (before: 9.14 µs)
// nearest searches of all bugs         [39.0 µs]   (before: 70.8 µs; 35.6 µs after the ring keys:
//   this world's ranges cover few chunks, so the occupied bits and the lazy cone cost a little)
// whole steps (bugs-simulator load --steps N):
//   3 579 bug world (1000 steps)  4.67 ms -> 3.94 ms
//   3 day world (5000 steps)      1.469 ms -> 1.083 ms (runs differ since the arc test)

// #12 giant items (two merged food blobs of radius 554 and 164 in the 3 day world, all other
// food <= 16) searched on their own instead of widening every search and area query
// whole steps (bugs-simulator load --steps N), identical results:
//   3 day world (5000 steps)      1.070 ms -> 1.002 ms (searches) -> 0.906 ms (area queries)
//   3 579 bug world (1000 steps)  unchanged (largest food radius 56, no giants)
