//! The in-game menu (Ctrl+Insert by default).

use alloc::format;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;
use core::cell::RefCell;

use viper::menu::Event;
use viper::{Game, Menu, MenuHandler, Page, Result, Row};

use crate::fw::Core;
use crate::tiers::{self, TIERS};

pub type Shared = Rc<RefCell<Core>>;

const MAIN: u32 = 1;
const TIER: u32 = 2;
const TARGET: u32 = 3;
const WORLD: u32 = 4;
const RANGE: u32 = 5;
const BENCH: u32 = 6;
const LAYOUT: u32 = 7;
const STATS: u32 = 8;
const INSIGHTS: u32 = 9;
const STUTTER: u32 = 10;

const SPIKES: [f32; 5] = [33.0, 50.0, 75.0, 100.0, 150.0];
const REFRESH: [u64; 4] = [250, 500, 1000, 2000];

const TARGETS: [f32; 13] = [30.0, 40.0, 45.0, 50.0, 60.0, 72.0, 75.0, 90.0, 100.0, 120.0, 144.0, 165.0, 240.0];
const DENSITIES: [Option<f32>; 7] = [None, Some(1.0), Some(0.75), Some(0.5), Some(0.25), Some(0.1), Some(0.0)];
const RADII: [f32; 6] = [150.0, 200.0, 300.0, 400.0, 600.0, 900.0];

fn dens(d: Option<f32>) -> String {
    d.map_or_else(|| String::from("by tier"), |v| format!("{:.0}%", v * 100.0))
}

fn next_density(d: Option<f32>) -> Option<f32> {
    let i = DENSITIES.iter().position(|x| *x == d).unwrap_or(0);
    DENSITIES[(i + 1) % DENSITIES.len()]
}

pub struct FpsMenu {
    pub core: Shared,
}

fn rows(id: u32, c: &Core, now: u64) -> Vec<Row> {
    let cfg = &c.cfg;
    match id {
        MAIN => vec![
            Row::toggle("Overlay", cfg.overlay).description("FPS, frame times, lows and tier on screen"),
            Row::toggle("Frame-time graph", cfg.graph),
            Row::toggle("Full stats", cfg.full).description("Median, P99, jitter, stutter, hitches, pools, mod cost"),
            Row::toggle("Tip line", cfg.tips).description("The top insight on the overlay"),
            Row::toggle("Auto-tune", cfg.auto).description("Steps the quality tier to hold the target FPS"),
            Row::submenu("Target FPS").detail(format!("{:.0}", cfg.target_fps)),
            Row::submenu("Quality tier").detail(TIERS[c.tier].name),
            Row::submenu("Auto-tune range").detail(format!("{}-{}", TIERS[cfg.best].name, TIERS[cfg.worst].name)),
            Row::submenu("World and density"),
            Row::submenu("Stutter and flicker"),
            Row::submenu("Insights").detail(format!("{}", c.insights.len())),
            Row::submenu("Benchmark").detail(c.last_bench.clone().unwrap_or_default()),
            Row::submenu("Overlay position"),
            Row::submenu("Live stats"),
            Row::action("Reset stats"),
            Row::action("Save settings").description("Writes mods\\viper_fps\\settings.toml"),
            Row::action("Reload perf.xml").description("Re-reads mods\\viper_fps\\perf.xml (or the built-in one)"),
            Row::action("Restore game defaults").description("Tier ULTRA, no overrides, auto-tune off"),
        ],
        INSIGHTS => {
            let mut r: Vec<Row> = c.insights.iter().map(|i| Row::action(i.title.clone()).description(i.action.clone())).collect();
            if r.is_empty() {
                r.push(Row::action("No insights yet").description("Play a while; data builds across sessions"));
            }
            r.push(Row::action("Write report now").description("mods\\viper_fps\\insights\\insights.txt"));
            r.push(Row::action("Reset insight data").description("Forget every session so far"));
            r
        }
        STUTTER => vec![
            Row::toggle("Hitch damper", cfg.damper).description("3 hitches in 6 s: traffic to 55% for 25 s, then back"),
            Row::toggle("Speed guard", cfg.speed_guard).description("Traffic to 70% while driving over 90 km/h (streaming)"),
            Row::toggle("Smooth tier fades", cfg.smooth).description("Post-FX fade over 1.5 s instead of popping"),
            Row::toggle("Safe culling", cfg.safe_cull).description("Culler removes only what the camera can't see"),
            Row::toggle("Adaptive hitch detect", cfg.adaptive_hitch).description("A hitch must also be 2x the recent median frame"),
            Row::action("Hitch threshold").detail(format!("{:.0} ms", cfg.spike_ms)),
            Row::action("Overlay refresh").detail(format!("{} ms", cfg.overlay_ms)).description("Slower refresh = calmer numbers, less UI work"),
            Row::action("Status").detail(if c.damping(now) { String::from("DAMPING") } else if c.scale < 0.999 { String::from("SPEED GUARD") } else { String::from("normal") }),
        ],
        TIER => TIERS
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let what = match i {
                    0 => "The game's own look",
                    1 => "No grain, chromatic aberration, lens distortion; 85% parked cars",
                    2 => "+ no motion blur, lens flares, DoF; 75% traffic",
                    3 => "+ no bloom, vignette; 50% traffic, no rain, cull past 300 m",
                    _ => "+ no local exposure; 25% traffic, cull past 200 m",
                };
                Row::action(t.name).detail(if i == c.tier { "ON" } else { "" }).description(what)
            })
            .collect(),
        TARGET => TARGETS
            .iter()
            .map(|t| Row::action(format!("{t:.0} FPS")).detail(if *t == cfg.target_fps { "ON" } else { "" }))
            .collect(),
        RANGE => vec![
            Row::action("Prettiest allowed").detail(TIERS[cfg.best].name),
            Row::action("Lightest allowed").detail(TIERS[cfg.worst].name),
        ],
        WORLD => vec![
            Row::action("Traffic density").detail(dens(cfg.ov.traffic)),
            Row::action("Parked cars").detail(dens(cfg.ov.parked)),
            Row::toggle("No rain", cfg.ov.no_rain || TIERS[c.tier].no_rain).description("Holds rain at 0 (tiers LOW and POTATO always do)"),
            Row::toggle("Lock clear weather", cfg.ov.clear_weather),
            Row::toggle("Keep game post-FX", cfg.ov.keep_postfx).description("Tiers change only density and culling"),
            Row::toggle("Ambient culler", c.cull_radius().is_some()).description("Removes far-off ambient cars and people every 4 s"),
            Row::action("Cull radius").detail(format!("{:.0} m", c.cull_radius().or(cfg.ov.cull_radius).unwrap_or(300.0))),
            Row::action("Cull now").detail(format!("{} total", c.culled)),
        ],
        BENCH => vec![
            Row::action("Run 30 s"),
            Row::action("Run 60 s"),
            Row::action("Run 120 s"),
            Row::action("Stop now"),
            Row::action("Last result").detail(c.last_bench.clone().unwrap_or_else(|| String::from("none"))).description("avg / 1% / 0.1% FPS; all in mods\\viper_fps\\bench"),
        ],
        LAYOUT => vec![
            Row::action("Move right"),
            Row::action("Move left"),
            Row::action("Move down"),
            Row::action("Move up"),
            Row::action("Bigger").detail(format!("{:.2}x", cfg.scale)),
            Row::action("Smaller"),
            Row::action("Top right corner"),
            Row::action("Reset position"),
        ],
        STATS => {
            let s = &c.summary;
            let d = |l: &str, v: String| Row::action(String::from(l)).detail(v);
            vec![
                d("Average", format!("{:.1} fps  {:.2} ms", s.avg_fps, s.avg_ms)),
                d("1% low", format!("{:.1} fps", s.low1_fps)),
                d("0.1% low", format!("{:.1} fps", s.low01_fps)),
                d("Median / P99", format!("{:.2} / {:.2} ms", s.median_ms, s.p99_ms)),
                d("Min / Max", format!("{:.2} / {:.1} ms", s.min_ms, s.max_ms)),
                d("Jitter", format!("{:.2} ms", s.jitter_ms)),
                d("Stutter", format!("{:.2}%", s.stutter_pct)),
                d("Samples", format!("{} in window, {} total", s.samples, c.ring.total)),
                d("Hitches", format!("{} (>{:.0} ms)", c.spike_total, cfg.spike_ms)),
                d("Pools", format!("{} peds {} veh {} obj", c.pools.0, c.pools.1, c.pools.2)),
                d("Mod cost", format!("{:.2} ms per second", c.cost_last_us as f32 / 1000.0)),
                d("Hitches this session", format!("{}", c.hitches_session)),
                d("Speed / camera turn", format!("{:.0} km/h / {:.0} deg/s", c.ctx.speed * 3.6, c.ctx.cam_turn)),
                d("Sessions / play", format!("{} / {:.0} min", c.data.sessions, c.data.play_ms as f32 / 60_000.0)),
                d("Governor", match c.gov.banned_tier(now) {
                    Some(b) => format!("avoiding {}", TIERS[b].name),
                    None => String::from(if cfg.auto { "on" } else { "off" }),
                }),
            ]
        }
        _ => Vec::new(),
    }
}

fn title(id: u32) -> &'static str {
    match id {
        MAIN => "VIper FPS Framework",
        TIER => "Quality tier",
        TARGET => "Target FPS",
        RANGE => "Auto-tune range",
        WORLD => "World and density",
        BENCH => "Benchmark",
        LAYOUT => "Overlay position",
        STATS => "Live stats",
        INSIGHTS => "Insights",
        STUTTER => "Stutter and flicker",
        _ => "",
    }
}

fn page(id: u32, c: &Core, now: u64) -> Page {
    Page::new(id, title(id), rows(id, c, now))
}

impl MenuHandler for FpsMenu {
    fn open(&mut self, g: &Game<'_>) -> Result<Page> {
        Ok(page(MAIN, &self.core.borrow(), g.now_ms()))
    }

    fn event(&mut self, g: &Game<'_>, menu: &mut Menu, event: Event) -> Result<()> {
        let now = g.now_ms();
        let mut c = self.core.borrow_mut();
        let (pid, row, on) = match event {
            Event::Selected { page, row } => (page, row, None),
            Event::Toggled { page, row, on } => (page, row, Some(on)),
            _ => return Ok(()),
        };
        let mut push = None;
        match (pid, row) {
            (MAIN, 0) => c.cfg.overlay = on.unwrap_or(!c.cfg.overlay),
            (MAIN, 1) => c.cfg.graph = on.unwrap_or(!c.cfg.graph),
            (MAIN, 2) => c.cfg.full = on.unwrap_or(!c.cfg.full),
            (MAIN, 3) => c.cfg.tips = on.unwrap_or(!c.cfg.tips),
            (MAIN, 4) => {
                let v = on.unwrap_or(!c.cfg.auto);
                c.set_auto(v);
            }
            (MAIN, 5) => push = Some(TARGET),
            (MAIN, 6) => push = Some(TIER),
            (MAIN, 7) => push = Some(RANGE),
            (MAIN, 8) => push = Some(WORLD),
            (MAIN, 9) => push = Some(STUTTER),
            (MAIN, 10) => {
                c.refresh_insights();
                push = Some(INSIGHTS);
            }
            (MAIN, 11) => push = Some(BENCH),
            (MAIN, 12) => push = Some(LAYOUT),
            (MAIN, 13) => push = Some(STATS),
            (MAIN, 14) => c.reset_stats(),
            (MAIN, 15) => {
                c.cfg.save(g)?;
                let _ = g.notify("FPS framework settings saved");
            }
            (MAIN, 16) => {
                c.applied.reload(g)?;
                c.apply(g)?;
                let _ = g.notify("perf.xml reloaded");
            }
            (MAIN, 17) => {
                c.restore_defaults(g);
                let _ = g.notify("Game defaults restored");
            }

            (INSIGHTS, i) => {
                let n = c.insights.len().max(1);
                if i < c.insights.len() {
                    let a = c.insights[i].action.clone();
                    let _ = g.notify(&a);
                } else if i == n {
                    c.refresh_insights();
                    c.save_insights(g);
                    let _ = g.notify("Insights written to mods\\viper_fps\\insights\\insights.txt");
                } else if i == n + 1 {
                    c.reset_insights(g);
                    let _ = g.notify("Insight data reset");
                }
            }

            (STUTTER, 0) => c.cfg.damper = on.unwrap_or(!c.cfg.damper),
            (STUTTER, 1) => c.cfg.speed_guard = on.unwrap_or(!c.cfg.speed_guard),
            (STUTTER, 2) => c.cfg.smooth = on.unwrap_or(!c.cfg.smooth),
            (STUTTER, 3) => c.cfg.safe_cull = on.unwrap_or(!c.cfg.safe_cull),
            (STUTTER, 4) => c.cfg.adaptive_hitch = on.unwrap_or(!c.cfg.adaptive_hitch),
            (STUTTER, 5) => {
                let i = SPIKES.iter().position(|v| *v >= c.cfg.spike_ms).unwrap_or(0);
                c.cfg.spike_ms = SPIKES[(i + 1) % SPIKES.len()];
            }
            (STUTTER, 6) => {
                let i = REFRESH.iter().position(|v| *v >= c.cfg.overlay_ms).unwrap_or(0);
                c.cfg.overlay_ms = REFRESH[(i + 1) % REFRESH.len()];
            }

            (TIER, i) if i < TIERS.len() => c.set_tier(g, i, "menu")?,
            (TARGET, i) if i < TARGETS.len() => c.set_target(TARGETS[i]),
            (RANGE, 0) => {
                let b = (c.cfg.best + 1) % (c.cfg.worst + 1);
                let w = c.cfg.worst;
                c.set_range(b, w);
            }
            (RANGE, 1) => {
                let w = if c.cfg.worst >= tiers::WORST { c.cfg.best } else { c.cfg.worst + 1 };
                let b = c.cfg.best;
                c.set_range(b, w);
            }

            (WORLD, 0) => {
                c.cfg.ov.traffic = next_density(c.cfg.ov.traffic);
                c.apply(g)?;
            }
            (WORLD, 1) => {
                c.cfg.ov.parked = next_density(c.cfg.ov.parked);
                c.apply(g)?;
            }
            (WORLD, 2) => {
                c.cfg.ov.no_rain = on.unwrap_or(!c.cfg.ov.no_rain);
                c.apply(g)?;
            }
            (WORLD, 3) => {
                c.cfg.ov.clear_weather = on.unwrap_or(!c.cfg.ov.clear_weather);
                c.apply(g)?;
            }
            (WORLD, 4) => {
                c.cfg.ov.keep_postfx = on.unwrap_or(!c.cfg.ov.keep_postfx);
                c.apply(g)?;
            }
            (WORLD, 5) => c.cfg.ov.cull = Some(on.unwrap_or(c.cull_radius().is_none())),
            (WORLD, 6) => {
                let cur = c.cull_radius().or(c.cfg.ov.cull_radius).unwrap_or(300.0);
                let i = RADII.iter().position(|r| *r >= cur).unwrap_or(0);
                c.cfg.ov.cull_radius = Some(RADII[(i + 1) % RADII.len()]);
            }
            (WORLD, 7) => {
                let r = c.cull_radius().or(c.cfg.ov.cull_radius).unwrap_or(300.0);
                let (v, p) = c.cull(g, r, 64)?;
                let _ = g.notify(&format!("Culled {v} vehicles, {p} people past {r:.0} m"));
            }

            (BENCH, 0) => c.start_bench(g, 30),
            (BENCH, 1) => c.start_bench(g, 60),
            (BENCH, 2) => c.start_bench(g, 120),
            (BENCH, 3) => c.stop_bench(g),

            (LAYOUT, 0) => c.cfg.x += 40.0,
            (LAYOUT, 1) => c.cfg.x = (c.cfg.x - 40.0).max(0.0),
            (LAYOUT, 2) => c.cfg.y += 40.0,
            (LAYOUT, 3) => c.cfg.y = (c.cfg.y - 40.0).max(0.0),
            (LAYOUT, 4) => c.cfg.scale = (c.cfg.scale + 0.25).min(6.0),
            (LAYOUT, 5) => c.cfg.scale = (c.cfg.scale - 0.25).max(0.75),
            (LAYOUT, 6) => {
                c.cfg.x = 1920.0 - 380.0 * c.cfg.scale / 2.0;
                c.cfg.y = 18.0;
            }
            (LAYOUT, 7) => {
                c.cfg.x = 18.0;
                c.cfg.y = 18.0;
                c.cfg.scale = 2.0;
            }
            _ => {}
        }
        if let Some(id) = push {
            menu.push(page(id, &c, now));
            return Ok(());
        }
        if let Some(p) = menu.page_mut() {
            if p.id == pid {
                p.set_rows(rows(pid, &c, now));
            }
        }
        Ok(())
    }
}
