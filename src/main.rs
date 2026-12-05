#![deny(unused_imports)]

use app_utils::{color_to_slint_rgba_f32_color, RateMeter, StepClock};
use bugs_lib::brain;
use bugs_lib::color::Color;
use bugs_lib::env_presets;
use bugs_lib::environment::{Rules, SeededEnvironment};
use bugs_lib::genome::GeneRegion;
use bugs_lib::math::{noneg_float, Angle, NoNeg, Point};
use bugs_lib::species::{Method, SpeciesId, TreeFilter};
use bugs_lib::time_point::{StaticTimePoint, TimePoint as _};
use bugs_lib::utils::{pretty_duration, Float};
use clap::Parser;
use rand::Rng;
use render::sdl::{SdlBrainRenderModel, SdlEnvironmentRenderModel, SdlReactorRenderer};
use render::vulkan::{VulkanBrainRenderModel, VulkanEnvironmentRenderModel};
use render::{
    BrainRenderer, Camera, EnvironmentDisplayMode, EnvironmentRenderer, SpeciesReference, ViewZoom,
};
use slint::{CloseRequestResponse, ComponentHandle, PlatformError, Timer, TimerMode};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

mod app_utils;
mod phylogeny_view;
mod render;

slint::slint! {
    export { MainWindow, BugInfo, EnvInfo, DisplayTool, TreeBar, TreeInfo } from "src/main.slint";
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Tool {
    Nuke,
    Food,
    SpawnBug,
    None,
}

impl From<Tool> for DisplayTool {
    fn from(value: Tool) -> Self {
        match value {
            Tool::Nuke => Self::Nuke,
            Tool::Food => Self::Food,
            Tool::SpawnBug => Self::SpawnBug,
            Tool::None => Self::None,
        }
    }
}

impl From<DisplayTool> for Tool {
    fn from(value: DisplayTool) -> Self {
        match value {
            DisplayTool::Nuke => Self::Nuke,
            DisplayTool::Food => Self::Food,
            DisplayTool::SpawnBug => Self::SpawnBug,
            DisplayTool::None => Self::None,
        }
    }
}

pub const NUKE_RADIUS: NoNeg<Float> = noneg_float(200.);

struct State {
    environment: SeededEnvironment<StaticTimePoint>,
    camera: Camera,
    environment_render_model: RefCell<EnvironmentRenderer<StaticTimePoint>>,
    brain_render_model: RefCell<BrainRenderer>,
    reactor_renderer: RefCell<SdlReactorRenderer>,
    /// Zoom of the neural net (index 0) and bio reactor (index 1) views.
    view_zooms: [ViewZoom; 2],
    selected_bug_id: Option<usize>,
    time_speed: f64,
    pause: bool,
    selected_node: Option<(usize, usize)>,
    /// Simulation steps, for measuring ticks per second.
    tick_meter: RateMeter,
    active_tool: Tool,
    tool_action_point: Option<Point<Float>>,
    tool_action_active: bool,
    environment_display_mode: EnvironmentDisplayMode,
    display_crc: bool,
    do_render: bool,
    desired_tps: f64,
    quality_deterioration: u32,
    show_phylogeny: bool,
    phylogeny_filter: TreeFilter,
    /// Species of the selected bug, used by species display modes. Outlives the bug.
    species_reference: Option<SpeciesReference>,
    /// Species shown in each row of each phylogenetic tree (indexed like [`TREE_METHODS`]).
    tree_rows: RefCell<[Vec<SpeciesId>; 2]>,
    /// Rebuild trees on the next frame instead of waiting for the periodic update.
    trees_outdated: Cell<bool>,
    /// Bug the camera was last moved to from a tree (method, species, bug id),
    /// so that clicking the same species again moves to its next member.
    last_jump: Option<(Method, SpeciesId, usize)>,
}

/// Centers the camera on a living member of the species and selects it. Repeated calls for the
/// same species go through its members one by one; the first one is the member nearest to the
/// center of the view. Deselects the bug if the species has no living members.
/// Longest wall time a single tick callback catches up.
const MAX_TICK_BACKLOG: Duration = Duration::from_millis(250);
/// Longest wall time a tick callback may spend running simulation steps.
const TICK_TIME_BUDGET: Duration = Duration::from_millis(50);

/// Interval of the tick timer for `tps` steps per second. Callbacks needn't match steps (several
/// steps may run per callback), so it is kept within sensible bounds.
fn tick_timer_interval(tps: f64) -> Duration {
    Duration::from_secs_f64(1. / tps).clamp(Duration::from_millis(4), Duration::from_millis(33))
}

/// Brain view node selection: layers with incoming connections and nodes per such layer.
const SELECTABLE_LAYERS: usize = 2;
const SELECTABLE_NODES: usize = if brain::HIDDEN_SIZE < brain::OUTPUT_SIZE {
    brain::HIDDEN_SIZE
} else {
    brain::OUTPUT_SIZE
};

/// Region code used by the gene view in main.slint to pick a gene color.
fn gene_region_code(region: GeneRegion) -> i32 {
    match region {
        GeneRegion::BrainL0Weight { neuron } => (neuron % 2) as i32,
        GeneRegion::BrainL1Weight { output } => 2 + (output % 2) as i32,
        GeneRegion::BrainL0Bias => 4,
        GeneRegion::BrainL1Bias => 5,
        GeneRegion::MaxAge => 6,
        GeneRegion::Size => 7,
        GeneRegion::BabyChargeCapacityPerSize => 8,
        GeneRegion::VisionRange => 9,
        GeneRegion::Color => 10,
        GeneRegion::NewbornSize => 11,
        GeneRegion::EmbryoGrowthShare => 12,
        GeneRegion::Provision => 13,
        GeneRegion::Consumption => 14,
        GeneRegion::WasteThreshold => 15,
        GeneRegion::Enzyme => 16,
        GeneRegion::Drain => 17,
        GeneRegion::Shape => 18,
        GeneRegion::Decoration => 19,
        GeneRegion::Aspect => 20,
        GeneRegion::Unused => 21,
    }
}

fn jump_to_member(
    state: &mut State,
    method: Method,
    species: SpeciesId,
    canvas_size: (Float, Float),
) {
    let view_center = Point::from((canvas_size.0 / 2., canvas_size.1 / 2.));
    let members: Vec<(usize, Point<Float>)> = state
        .environment
        .bugs()
        .filter(|b| b.species().get(method) == species)
        .map(|b| (b.id(), b.position()))
        .collect();

    let target = match state.last_jump {
        Some((m, s, last)) if m == method && s == species => members
            .iter()
            .filter(|(id, _)| *id > last)
            .min_by_key(|(id, _)| *id)
            .or_else(|| members.iter().min_by_key(|(id, _)| *id)),
        _ => {
            let world_center = &(!&state.camera.transformation()).unwrap() * &view_center;
            members.iter().min_by(|a, b| {
                (a.1 - world_center)
                    .len()
                    .total_cmp(&(b.1 - world_center).len())
            })
        }
    }
    .copied();

    match target {
        Some((bug_id, position)) => {
            if canvas_size.0 > 0. && canvas_size.1 > 0. {
                let on_screen = &state.camera.transformation() * &position;
                state.camera.add_translation(view_center - on_screen);
            }
            state.selected_bug_id = Some(bug_id);
            state.last_jump = Some((method, species, bug_id));
        }
        None => {
            state.selected_bug_id = None;
            state.last_jump = None;
        }
    }
}

/// Methods of the phylogenetic trees in the order they are shown.
const TREE_METHODS: [Method; 2] = [Method::Incremental, Method::Clustering];

impl State {
    /// Follows the selected bug while it is alive (its species can change when a species splits).
    /// A species picked in a tree stays the reference even while one of its bugs is selected.
    fn refresh_species_reference(&mut self) {
        if matches!(
            self.species_reference,
            Some(SpeciesReference::Species { .. })
        ) {
            return;
        }
        if let Some(reference) = self
            .selected_bug_id
            .and_then(|id| self.environment.find_bug_by_id(id))
            .map(|bug| SpeciesReference::of_bug(&bug))
        {
            self.species_reference = Some(reference);
        }
    }
}

#[derive(Parser)]
#[command(version, about, long_about = None)]
enum Args {
    New(NewCommand),
    Load(LoadCommand),
}

#[derive(clap::ValueEnum, Clone, Debug, PartialEq)]
#[clap(rename_all = "kebab_case")]
enum EnvPreset {
    NestedRects,
    Circle,
}

#[derive(clap::ValueEnum, Clone, Debug, PartialEq)]
#[clap(rename_all = "kebab_case")]
enum Renderer {
    Sdl,
    Vulkan,
}

/// Generates simulation environment from one of builtin presets
#[derive(Parser)]
struct NewCommand {
    #[arg(short, long)]
    env_preset: EnvPreset,
    #[arg(short, long)]
    renderer: Renderer,
    /// Metabolic rates grow with size^0.75 (Kleiber's law): small bugs live faster
    #[arg(long)]
    kleiber: bool,
    /// Food of the same resource closer than this fraction of the average radius attracts,
    /// so it tends to merge
    #[arg(long, default_value_t = bugs_lib::physics::FOOD_ATTRACTION_RANGE)]
    food_attraction_range: Float,
    /// How food attraction changes with distance within the range: inverse-square or constant
    #[arg(long, default_value_t = bugs_lib::environment::AttractionFalloff::default())]
    food_attraction_falloff: bugs_lib::environment::AttractionFalloff,
}

/// Loads simulation environment from json save file
#[derive(Parser)]
struct LoadCommand {
    #[arg(short, long)]
    save_file: Option<PathBuf>,
    #[arg(short, long, default_value = "sdl")]
    renderer: Renderer,
}

pub fn main() -> Result<(), PlatformError> {
    let (save_path, environment, renderer) = match Args::parse() {
        Args::New(command) => {
            let exe_path = std::env::current_exe().unwrap();
            let exe_dir = exe_path.parent().unwrap();
            let save_path = exe_dir.join("save.json");

            let rules = Rules {
                kleiber: command.kleiber,
                food_attraction_range: command.food_attraction_range,
                food_attraction_falloff: command.food_attraction_falloff,
            };
            (
                save_path,
                match command.env_preset {
                    EnvPreset::NestedRects => env_presets::less_food_further_from_center(
                        StaticTimePoint::default(),
                        rand::rng().random(),
                    ),
                    EnvPreset::Circle => env_presets::one_big_circle(
                        StaticTimePoint::default(),
                        rand::rng().random(),
                    ),
                }
                .with_rules(rules),
                command.renderer,
            )
        }
        Args::Load(command) => {
            let save_path = command.save_file.unwrap_or_else(|| {
                let exe_path = std::env::current_exe().unwrap();
                let exe_dir = exe_path.parent().unwrap();
                exe_dir.join("save.json")
            });
            (
                save_path.clone(),
                serde_json::from_str(&std::fs::read_to_string(&save_path).unwrap()).unwrap(),
                command.renderer,
            )
        }
    };

    println!(
        "save_path: {:?}, (exist: {})",
        save_path,
        save_path.exists()
    );

    let state = Rc::new(RefCell::new(State {
        environment,
        selected_bug_id: None,
        camera: Default::default(),
        environment_render_model: match renderer {
            Renderer::Sdl => RefCell::new(EnvironmentRenderer::new(
                SdlEnvironmentRenderModel::default(),
            )),
            Renderer::Vulkan => RefCell::new(EnvironmentRenderer::new(
                VulkanEnvironmentRenderModel::default(),
            )),
        },
        brain_render_model: match renderer {
            Renderer::Sdl => RefCell::new(BrainRenderer::new(SdlBrainRenderModel::default())),
            Renderer::Vulkan => RefCell::new(BrainRenderer::new(VulkanBrainRenderModel::default())),
        },
        // Draws into a CPU buffer, so it is used with either renderer
        reactor_renderer: RefCell::new(SdlReactorRenderer::default()),
        view_zooms: Default::default(),
        time_speed: 1.,
        pause: true,
        selected_node: None,
        tick_meter: RateMeter::new(Duration::from_secs(1), Instant::now()),
        active_tool: Tool::None,
        tool_action_point: None,
        tool_action_active: false,
        environment_display_mode: EnvironmentDisplayMode::Optic,
        do_render: true,
        desired_tps: 30.,
        quality_deterioration: 1,
        display_crc: false,
        show_phylogeny: false,
        phylogeny_filter: TreeFilter::All,
        species_reference: None,
        tree_rows: Default::default(),
        trees_outdated: Cell::new(false),
        last_jump: None,
    }));

    let (ctrl_c_tx, ctrl_c_rx) = std::sync::mpsc::channel();
    ctrlc::set_handler(move || {
        ctrl_c_tx
            .send(())
            .expect("Could not send signal on channel.")
    })
    .expect("Error setting Ctrl-C handler");

    // Simulation steps are not tied to timer callbacks: Slint timers fire only between event loop
    // iterations (which wait for rendering and vsync) and repeated timers re-arm from the moment
    // they fired, so callbacks come at a lower and uneven rate than requested. Instead, every
    // callback runs the steps owed since the previous one (elapsed time * desired tps), each
    // advancing simulated time by `time_speed / desired_tps`.
    let timer = Rc::new(Timer::default());
    let mut last_tick_instant = Instant::now();
    let mut step_clock = StepClock::default();

    {
        let weak_state = Rc::downgrade(&state);
        timer.start(TimerMode::Repeated, tick_timer_interval(30.), move || {
            let now = Instant::now();
            // after a long stall (e.g. window dragged) don't try to catch up all of it
            let elapsed = (now - last_tick_instant).min(MAX_TICK_BACKLOG);
            last_tick_instant = now;
            let state = weak_state.upgrade().unwrap();
            let mut state = state.borrow_mut();
            if state.pause {
                step_clock.reset();
            } else {
                if state.tool_action_active {
                    if let Some(tool_action_point) = state.tool_action_point {
                        match state.active_tool {
                            Tool::Nuke => state
                                .environment
                                .irradiate_area(tool_action_point, NUKE_RADIUS),
                            Tool::Food => state.environment.add_food(tool_action_point),
                            Tool::SpawnBug => state.environment.add_bug(tool_action_point),
                            Tool::None => {}
                        }
                    }
                }

                let steps = step_clock.advance(elapsed, state.desired_tps);
                let step = Duration::from_secs_f64(state.time_speed / state.desired_tps);
                for _ in 0..steps {
                    state.environment.proceed(step);
                    state.tick_meter.record(Instant::now());
                    // the machine can't keep up: drop the remaining steps (fall behind) instead
                    // of freezing the UI
                    if now.elapsed() > TICK_TIME_BUDGET {
                        break;
                    }
                }
                state.refresh_species_reference();
            }
        });
    }

    let weak_timer = Rc::downgrade(&timer);
    let set_desired_tps = move |state: &mut State, tps: f64| {
        let timer = weak_timer.upgrade().unwrap();
        timer.set_interval(tick_timer_interval(tps));
        state.desired_tps = tps;
    };

    let main_window = MainWindow::new().unwrap();

    {
        let weak_state = Rc::downgrade(&state);
        main_window.on_tool_clicked(move |tool: DisplayTool| {
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();
            state.active_tool = tool.into();
        })
    }

    {
        let weak_state = Rc::downgrade(&state);
        main_window.on_pointer_event(move |event_type, button, x: f32, y: f32| {
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();

            let point: Point<_> = &(!&state.camera.transformation()).unwrap()
                * &Point::from((x as Float, y as Float));

            if event_type == 0 {
                if button == 0 {
                    // the bug whose body is under the pointer (or nothing), with a small tolerance
                    // for tiny bugs
                    const TOLERANCE: Float = 3.;
                    let clicked = state
                        .environment
                        .bugs()
                        .filter(|bug| {
                            (point - bug.position()).len() <= bug.bounding_radius() + TOLERANCE
                                && bugs_lib::shape::point_separation(
                                    &bug.hit_shape(),
                                    point.into(),
                                    bugs_lib::shape::V2::new(1., 0.),
                                )
                                .distance(bug.hit_shape().radius, 0.)
                                    <= TOLERANCE
                        })
                        .min_by(|a, b| {
                            (point - a.position())
                                .len()
                                .partial_cmp(&(point - b.position()).len())
                                .unwrap()
                        })
                        .map(|bug| bug.id());

                    if state.environment.bugs_count() > 0 {
                        state.selected_bug_id = clicked;
                        // Clicking in the world selects a bug (and its species) or nothing.
                        state.species_reference = None;
                        state.last_jump = None;
                        state.refresh_species_reference();
                        state.trees_outdated.set(true);
                    }
                    state.tool_action_active = false
                } else {
                    state.active_tool = Tool::None;
                }
            } else if event_type == 1 {
                if button == 0 {
                    state.tool_action_active = true
                }
            } else if event_type == 2 {
                state.tool_action_point = Some(point)
            } else if event_type == 3 {
                state.tool_action_point = None;
                state.tool_action_active = false
            }
        });
    }

    {
        let weak_state = Rc::downgrade(&state);
        main_window.on_view_zoom(move |view, x, y, steps| {
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();
            if let Some(zoom) = state.view_zooms.get_mut(view as usize) {
                zoom.zoom_at((x, y), steps);
            }
        });
    }

    {
        let weak_state = Rc::downgrade(&state);
        main_window.on_view_pan(move |view, dx, dy| {
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();
            if let Some(zoom) = state.view_zooms.get_mut(view as usize) {
                zoom.pan_by((dx, dy));
            }
        });
    }

    {
        let weak_state = Rc::downgrade(&state);
        main_window.on_view_reset(move |view| {
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();
            if let Some(zoom) = state.view_zooms.get_mut(view as usize) {
                zoom.reset();
            }
        });
    }

    {
        let weak_state = Rc::downgrade(&state);
        main_window.on_scroll_event(move |pos_x, pos_y, _delta_x, delta_y, shift, control| {
            let position = (pos_x as Float, pos_y as Float).into();

            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();

            let angle_delta_to_scale_division = |angle_delta: Float| {
                let base: Float = 1.2;
                base.powf(angle_delta.signum())
            };

            let angle_delta_to_translation_delta = |angle_delta: Float| {
                let velocity: Float = 10.; // px per step
                return velocity * angle_delta.signum();
            };

            // let delta_y = delta_y / 100.;

            if control {
                // zoom
                state.camera.concat_scale_centered(
                    angle_delta_to_scale_division(delta_y as Float),
                    position,
                    position,
                );
            } else if shift {
                // let delta_y = delta_y * 100.;

                // scroll horizontally
                state.camera.add_translation(
                    (angle_delta_to_translation_delta(delta_y as Float), 0.).into(),
                );
            } else {
                // scroll vertically
                state.camera.add_translation(
                    (0., angle_delta_to_translation_delta(delta_y as Float)).into(),
                );
            }

            true
        });
    }

    {
        let _weak_state = Rc::downgrade(&state);
        main_window.on_key_press_event(move |_text| false);
    }

    {
        let weak_state = Rc::downgrade(&state);
        let save_path = save_path.clone();
        main_window.on_key_release_event(move |text| {
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();

            let f1 = [0xEF, 0x9C, 0x84];
            let f2 = [0xEF, 0x9C, 0x85];
            let f3 = [0xEF, 0x9C, 0x86];

            if let Ok(lvl) = text.parse::<u32>() {
                if lvl > 0 {
                    state.time_speed = (2_u32).pow(lvl - 1) as f64;
                    // match lvl {
                    //     9 => set_desired_tps(240.),
                    //     8 => set_desired_tps(120.),
                    //     7 => set_desired_tps(60.),
                    //     _ => set_desired_tps(30.),
                    // }

                    match lvl {
                        1 => set_desired_tps(&mut state, 30.),
                        2 => set_desired_tps(&mut state, 60.),
                        3 => set_desired_tps(&mut state, 120.),
                        4 => set_desired_tps(&mut state, 240.),
                        5 => set_desired_tps(&mut state, 480.),
                        6 => set_desired_tps(&mut state, 960.),
                        7 => set_desired_tps(&mut state, 1920.),
                        8 => set_desired_tps(&mut state, 1920.),
                        9 => set_desired_tps(&mut state, 1920.),
                        _ => panic!("Oops"),
                    }
                }
                true
            } else if text.as_str().as_bytes() == f1 {
                state.environment_display_mode = state.environment_display_mode.clone().next();
                true
            } else if text.as_str().as_bytes() == f2 {
                state.environment.collect_unused_chunks();
                true
            } else if text.as_str().as_bytes() == f3 {
                state.do_render = !state.do_render;
                true
            } else if text == "q" {
                std::fs::write(
                    &save_path,
                    serde_json::to_string_pretty(&state.environment).unwrap(),
                )
                .unwrap();
                true
            } else if text == "t" {
                state.show_phylogeny = !state.show_phylogeny;
                true
            } else if text == " " {
                state.pause = !state.pause;
                true
            } else if text == "w" {
                let i = &mut state.selected_node.get_or_insert((0, 0)).1;
                *i = (*i + SELECTABLE_NODES - 1) % SELECTABLE_NODES;
                true
            } else if text == "a" {
                let i = &mut state.selected_node.get_or_insert((0, 0)).0;
                *i = (*i + SELECTABLE_LAYERS - 1) % SELECTABLE_LAYERS;
                true
            } else if text == "s" {
                let i = &mut state.selected_node.get_or_insert((0, 0)).1;
                *i = (*i + 1) % SELECTABLE_NODES;
                true
            } else if text == "d" {
                let i = &mut state.selected_node.get_or_insert((0, 0)).0;
                *i = (*i + 1) % SELECTABLE_LAYERS;
                true
            } else if text == "f" {
                state.selected_node = None;
                true
            } else if text == "," {
                if state.quality_deterioration > 0 {
                    state.quality_deterioration -= 1;
                }
                true
            } else if text == "." {
                state.quality_deterioration += 1;
                true
            } else {
                false
            }
        });
    }
    main_window.invoke_init_focus();

    let render_timer = Timer::default();

    {
        let desired_fps = match renderer {
            Renderer::Sdl => 30,
            Renderer::Vulkan => 15,
        };

        let render_interval = Duration::from_millis(1000 / desired_fps);

        let weak_state = Rc::downgrade(&state);
        let weak_window = main_window.as_weak();
        let save_path = save_path.clone();
        let mut frame_meter = RateMeter::new(Duration::from_secs(1), Instant::now());
        // bug id and chromosome checksum of the genes shown in the gene grid
        let mut shown_genes: Option<(usize, u64)> = None;
        let mut last_phylogeny_update: Option<Instant> = None;
        render_timer.start(TimerMode::Repeated, render_interval, move || {
            if let Some(window) = weak_window.upgrade() {
                let now = Instant::now();
                frame_meter.record(now);

                let state = weak_state.upgrade().unwrap();
                let state = state.borrow();

                let mut environment_render_model = state.environment_render_model.borrow_mut();

                let env_canvas_width = window.get_requested_env_canvas_width() as u32;
                let env_canvas_height = window.get_requested_env_canvas_height() as u32;
                // The window may not be laid out yet (e.g. on Wayland), and a 0×0 image panics in the renderer
                if state.do_render && env_canvas_width > 0 && env_canvas_height > 0 {
                    let texture = environment_render_model.render(
                        &state.environment,
                        &state.camera,
                        &state.selected_bug_id,
                        state.active_tool,
                        state.tool_action_point,
                        state.tool_action_active,
                        state.environment_display_mode.clone(),
                        state.species_reference.as_ref(),
                        env_canvas_width,
                        env_canvas_height,
                        state.quality_deterioration,
                    );
                    window.set_env_canvas(texture);
                }
                window.set_env_info(EnvInfo {
                    now: pretty_duration(
                        state
                            .environment
                            .now()
                            .duration_since(state.environment.creation_time()),
                    )
                    .into(),
                    pause: state.pause,
                    time_speed: state.time_speed as f32,
                    bugs_count: state.environment.bugs_count() as i32,
                    food_count: state.environment.food_count() as i32,
                    awake_food_count: state.environment.awake_food_count() as i32,
                    kleiber: state.environment.rules().kleiber,
                    food_attraction_range: state.environment.rules().food_attraction_range as f32,
                    food_attraction_falloff: state
                        .environment
                        .rules()
                        .food_attraction_falloff
                        .to_string()
                        .into(),
                });
                window.set_fps(frame_meter.rate(now) as f32);
                window.set_tps(state.tick_meter.rate(now) as f32);
                window.set_desired_fps(desired_fps as f32);
                window.set_desired_tps(state.desired_tps as f32);
                window.set_quality_deterioration(state.quality_deterioration as i32);
                window.set_display_mode(format!("{:?}", state.environment_display_mode).into());

                window.set_active_tool(state.active_tool.into());

                window.set_show_phylogeny(state.show_phylogeny);
                window.set_phylogeny_alive_only(state.phylogeny_filter == TreeFilter::AliveOnly);
                // Trees change slowly, no need to rebuild them every frame.
                if state.show_phylogeny
                    && (state.trees_outdated.take()
                        || last_phylogeny_update
                            .is_none_or(|t| now - t > Duration::from_millis(250)))
                {
                    last_phylogeny_update = Some(now);
                    let mut tree_rows = state.tree_rows.borrow_mut();
                    for (i, method) in TREE_METHODS.into_iter().enumerate() {
                        let (selected, note) = phylogeny_view::tree_selection(
                            &state.environment,
                            state.species_reference.as_ref(),
                            method,
                        );
                        let tree = phylogeny_view::tree(
                            state.environment.speciation(),
                            method,
                            state.environment.creation_time(),
                            state.environment.now(),
                            state.phylogeny_filter,
                            selected,
                            note,
                        );
                        tree_rows[i] = tree.rows;
                        match method {
                            Method::Incremental => window.set_incremental_tree(tree.info),
                            Method::Clustering => window.set_clustering_tree(tree.info),
                        }
                    }
                } else if !state.show_phylogeny {
                    last_phylogeny_update = None;
                }

                if let Some(bug) = state
                    .selected_bug_id
                    .and_then(|id| state.environment.find_bug_by_id(id))
                {
                    window.set_selected_bug_species(
                        format!(
                            "incremental #{}, clustering #{}",
                            bug.species().incremental,
                            bug.species().clustering
                        )
                        .into(),
                    );
                    // the gene grid is rebuilt only when the genes change (e.g. irradiation)
                    let genes_key = (bug.id(), u64::from(bug.crc().to_bits()));
                    if shown_genes != Some(genes_key) {
                        shown_genes = Some(genes_key);
                        window.set_selected_bug_genes(
                            bug.chromosome()
                                .genes
                                .iter()
                                .map(|x| *x as f32)
                                .collect::<Vec<_>>()[..]
                                .into(),
                        );
                        window.set_selected_bug_gene_regions(
                            (0..bug.chromosome().genes.len())
                                .map(|i| gene_region_code(GeneRegion::of(i)))
                                .collect::<Vec<_>>()[..]
                                .into(),
                        );
                    }
                    window.set_selected_bug_info(BugInfo {
                        age: bug.age(state.environment.now().clone()).unwrap() as f32,
                        color: color_to_slint_rgba_f32_color(bug.color()).into(),
                        id: bug.id() as i32,
                        rotation: bug.rotation().degrees() as f32,
                        size: bug.size().unwrap() as f32,
                        x: *bug.position().x() as f32,
                        y: *bug.position().y() as f32,
                        resources: bug
                            .resources()
                            .iter()
                            .map(|(r, amount)| {
                                let (red, green, blue) = render::resource_rgb(r);
                                ResourceInfo {
                                    name: r.name().into(),
                                    amount: amount.unwrap() as f32,
                                    color: slint::Color::from_rgb_u8(red, green, blue),
                                }
                            })
                            .collect::<Vec<_>>()[..]
                            .into(),
                        resources_total: bug.resources().total().unwrap() as f32,
                        capacity: bug.capacity().unwrap() as f32,
                        growth: bug.body().growth.unwrap() as f32,
                        max_growth: bug.max_growth().unwrap() as f32,
                        has_embryo: bug.embryo().is_some(),
                        embryo_growth: bug.embryo().map(|e| e.body().growth.unwrap()).unwrap_or(0.)
                            as f32,
                        embryo_growth_target: bug
                            .embryo()
                            .map(|e| e.growth_target().unwrap())
                            .unwrap_or(0.) as f32,
                        embryo_resources: bug
                            .embryo()
                            .map(|e| e.body().resources.total().unwrap())
                            .unwrap_or(0.) as f32,
                        embryo_twins: bug.embryo().map(|e| e.twins()).unwrap_or(0) as i32,
                        heat_rate: bug.last_reactor_log().heat as f32,
                        starvation_rate: bug.last_reactor_log().starvation as f32,
                        drain_strength: bug.drain_strength().unwrap() as f32,
                        vision_range: bug.vision_range().unwrap() as f32,
                        vision_arc: (bug.vision_half_arc().unwrap().degrees() * 2.) as f32,
                    });

                    if state.do_render {
                        let reactor_canvas_width =
                            window.get_requested_reactor_canvas_width() as u32;
                        let reactor_canvas_height =
                            window.get_requested_reactor_canvas_height() as u32;
                        if reactor_canvas_width > 0 && reactor_canvas_height > 0 {
                            let hover = window.get_reactor_hovered().then(|| {
                                (window.get_reactor_mouse_x(), window.get_reactor_mouse_y())
                            });
                            window.set_reactor_canvas(state.reactor_renderer.borrow_mut().render(
                                &bug,
                                reactor_canvas_width,
                                reactor_canvas_height,
                                hover,
                                state.view_zooms[1],
                            ));
                        }

                        if let Some(brain_log) = bug.last_brain_log() {
                            let brain_canvas_width =
                                window.get_requested_brain_canvas_width() as u32;
                            let brain_canvas_height =
                                window.get_requested_brain_canvas_height() as u32;

                            if brain_canvas_width > 0 && brain_canvas_height > 0 {
                                let mut brain_render_model = state.brain_render_model.borrow_mut();

                                window.set_brain_canvas(brain_render_model.render(
                                    bug.brain(),
                                    &brain_log,
                                    state.selected_node,
                                    state.view_zooms[0],
                                    window.get_brain_hovered().then(|| {
                                        (window.get_brain_mouse_x(), window.get_brain_mouse_y())
                                    }),
                                    brain_canvas_width,
                                    brain_canvas_height,
                                ));
                            }

                            window.set_selected_bug_last_brain_log(BugBrainLog {
                                input: BugBrainInput {
                                    color_of_nearest_bug: color_to_slint_rgba_f32_color(
                                        &brain_log
                                            .input
                                            .nearest_bug
                                            .as_ref()
                                            .map(|x| x.color.clone())
                                            .unwrap_or(Color {
                                                a: 0.,
                                                r: 0.,
                                                g: 0.,
                                                b: 0.,
                                            }),
                                    )
                                    .into(),
                                    direction_to_nearest_bug: brain_log
                                        .input
                                        .nearest_bug
                                        .as_ref()
                                        .map(|x| x.direction)
                                        .unwrap_or(Angle::from_radians(0.))
                                        .degrees()
                                        as f32,
                                    direction_to_nearest_food: brain_log
                                        .input
                                        .nearest_food
                                        .as_ref()
                                        .map(|x| x.direction)
                                        .unwrap_or(Angle::from_radians(0.))
                                        .degrees()
                                        as f32,
                                    rotation: brain_log.input.rotation.degrees() as f32,
                                    proximity_to_bug: brain_log
                                        .input
                                        .nearest_bug
                                        .as_ref()
                                        .map(|x| x.gap)
                                        .unwrap_or(noneg_float(1.))
                                        .unwrap()
                                        as f32,
                                    proximity_to_food: brain_log
                                        .input
                                        .nearest_food
                                        .as_ref()
                                        .map(|x| x.gap)
                                        .unwrap_or(noneg_float(1.))
                                        .unwrap()
                                        as f32,
                                },
                                output: BugBrainOutput {
                                    baby_charging_rate: brain_log.output.baby_charging_rate as f32,
                                    desired_rotation: (bug.rotation()
                                        + brain_log.output.relative_desired_rotation)
                                        .degrees()
                                        as f32,
                                    rotation_velocity: brain_log
                                        .output
                                        .rotation_velocity
                                        .unwrap()
                                        .degrees()
                                        as f32,
                                    velocity: brain_log.output.velocity as f32,
                                    growth_rate: brain_log.output.growth_rate.unwrap() as f32,
                                    drain_rate: brain_log.output.drain_rate.unwrap() as f32,
                                    expel_rate: brain_log.output.expel_rate.unwrap() as f32,
                                },
                            });
                        }
                    }
                }

                window.window().request_redraw();

                if let Ok(_) = ctrl_c_rx.try_recv() {
                    println!("\nSaving into: {:?}...", &save_path);
                    std::fs::write(
                        &save_path,
                        serde_json::to_string_pretty(&state.environment).unwrap(),
                    )
                    .unwrap();
                    window.window().hide().unwrap();
                }
            }
        });
    }

    {
        let weak_state = Rc::downgrade(&state);
        main_window
            .window()
            .on_close_requested(move || -> CloseRequestResponse {
                let state = weak_state.upgrade().unwrap();
                let state = state.borrow();
                std::fs::write(
                    &save_path,
                    serde_json::to_string_pretty(&state.environment).unwrap(),
                )
                .unwrap();
                CloseRequestResponse::HideWindow
            });
    }

    {
        let weak_state = Rc::downgrade(&state);
        main_window.on_phylogeny_alive_only_toggled(move |alive_only| {
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();
            state.phylogeny_filter = if alive_only {
                TreeFilter::AliveOnly
            } else {
                TreeFilter::All
            };
            state.trees_outdated.set(true);
        });
    }

    {
        let weak_state = Rc::downgrade(&state);
        let weak_window = main_window.as_weak();
        main_window.on_tree_clicked(move |tree_index, _x, y| {
            let window = weak_window.upgrade().unwrap();
            let state = weak_state.upgrade().unwrap();
            let mut state = state.try_borrow_mut().unwrap();
            let Some(method) = TREE_METHODS.get(tree_index as usize).copied() else {
                return;
            };
            let species = {
                let tree_rows = state.tree_rows.borrow();
                let rows = &tree_rows[tree_index as usize];
                let row = (y * rows.len() as f32).floor();
                (row >= 0.)
                    .then(|| rows.get(row as usize).copied())
                    .flatten()
            };
            if let Some(id) = species {
                // Picking a species replaces the selected bug as the reference.
                state.species_reference = Some(SpeciesReference::Species { method, id });
                state.trees_outdated.set(true);
                let canvas_size = (
                    window.get_requested_env_canvas_width() as Float,
                    window.get_requested_env_canvas_height() as Float,
                );
                jump_to_member(&mut state, method, id, canvas_size);
            }
        });
    }

    main_window.on_inv_color(|color| {
        slint::Color::from_argb_u8(
            color.alpha(),
            255 - color.red(),
            255 - color.green(),
            255 - color.blue(),
        )
    });

    main_window.run()
}
