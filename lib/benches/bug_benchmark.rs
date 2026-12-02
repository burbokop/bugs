use std::{
    f64::consts::PI,
    hint::black_box,
    ops::AddAssign,
    time::{Duration, SystemTime},
};

use bugs_lib::{
    env_presets,
    environment::{
        benchmark_internals, BugCreateInfo, Environment, FoodCreateInfo, SeededEnvironment,
    },
    math::{noneg_float, Angle},
    resources::{Resource, ResourceMap},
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

fn transfer_resources_from_food_to_bug(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xff]).into_rng();
    let the_beginning_of_times = FakeTime::default();

    {
        let mut environment = Environment::new(
            the_beginning_of_times.clone(),
            FoodCreateInfo::generate_vec(&mut rng, -50. ..50., -50. ..50., 0. ..1., 1024),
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

        let bug = benchmark_internals::find_bug_by_id(&mut environment, 512).unwrap();

        c.bench_function("transfer_resources_from_food_to_bug (small)", |b| {
            b.iter(|| {
                black_box(benchmark_internals::transfer_resources_from_food_to_bug(
                    &mut environment,
                    512,
                    &mut bug.borrow_mut(),
                    &ResourceMap::single(Resource::Hydrocarbon, noneg_float(0.00001)),
                ))
            })
        });
    }
    {
        let mut environment = Environment::new(
            the_beginning_of_times.clone(),
            FoodCreateInfo::generate_vec(&mut rng, -50. ..50., -50. ..50., 0. ..1., 16384),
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

        let bug = benchmark_internals::find_bug_by_id(&mut environment, 512).unwrap();

        c.bench_function("transfer_resources_from_food_to_bug (big)", |b| {
            b.iter(|| {
                black_box(benchmark_internals::transfer_resources_from_food_to_bug(
                    &mut environment,
                    8192,
                    &mut bug.borrow_mut(),
                    &ResourceMap::single(Resource::Hydrocarbon, noneg_float(0.00001)),
                ))
            })
        });
    }
    {
        let mut environment = Environment::new(
            the_beginning_of_times.clone(),
            FoodCreateInfo::generate_vec(
                &mut rng,
                -10000. ..10000.,
                -10000. ..10000.,
                0. ..1.,
                16384,
            ),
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

        let bug = benchmark_internals::find_bug_by_id(&mut environment, 512).unwrap();

        c.bench_function("transfer_resources_from_food_to_bug (big, far)", |b| {
            b.iter(|| {
                black_box(benchmark_internals::transfer_resources_from_food_to_bug(
                    &mut environment,
                    8192,
                    &mut bug.borrow_mut(),
                    &ResourceMap::single(Resource::Hydrocarbon, noneg_float(0.00001)),
                ))
            })
        });
    }
}

/// Food of random compositions and a bug that eats only some resources, so the "can eat" filter
/// of the nearest food search matters.
fn find_nearest_food_mixed(c: &mut Criterion) {
    let mut rng: Pcg64 = Seeder::from(&[0xfe]).into_rng();
    let food: Vec<FoodCreateInfo> = (0..16384)
        .map(|_| FoodCreateInfo {
            position: (rng.random_range(-50. ..50.), rng.random_range(-50. ..50.)).into(),
            // each resource present with probability 1/3
            resources: Resource::ALL
                .into_iter()
                .filter_map(|r| {
                    rng.random_bool(1. / 3.)
                        .then(|| (r, noneg_float(rng.random_range(0.1..1.))))
                })
                .collect(),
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
    let input: [f64; bugs_lib::brain::INPUT_SIZE] =
        std::array::from_fn(|_| rng.random_range(-1. ..1.));
    c.bench_function("brain_forward", |b| {
        b.iter(|| black_box(benchmark_internals::brain_forward(&bug, black_box(&input))))
    });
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

criterion_group!(
    benches,
    find_nearest_food,
    find_nearest_food_mixed,
    find_nearest_bug,
    transfer_resources_from_food_to_bug,
    brain_forward,
    environment_step,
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
