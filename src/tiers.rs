//! Quality tiers and applying them to the world: post-processing (a timecycle modifier from
//! `perf.xml`), traffic and parked-car density, rain, weather lock, ambient culling radius.
//!
//! Every change is recorded in [`Applied`] so it can be undone exactly (hot reload, "restore
//! everything", or the governor going back to the game's own settings).

use viper::{weather, DataFile, DataFileKind, Game, Result};

/// One quality tier. `None` means "leave the game's own value".
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tier {
    pub name: &'static str,
    pub modifier: Option<&'static str>,
    pub traffic: Option<f32>,
    pub parked: Option<f32>,
    pub no_rain: bool,
    /// Ambient peds/vehicles further than this (m) are culled.
    pub cull_radius: Option<f32>,
}

pub const TIERS: [Tier; 5] = [
    Tier { name: "ULTRA", modifier: None, traffic: None, parked: None, no_rain: false, cull_radius: None },
    Tier { name: "HIGH", modifier: Some("viper_fps_high"), traffic: None, parked: Some(0.85), no_rain: false, cull_radius: None },
    Tier { name: "MEDIUM", modifier: Some("viper_fps_medium"), traffic: Some(0.75), parked: Some(0.6), no_rain: false, cull_radius: None },
    Tier { name: "LOW", modifier: Some("viper_fps_low"), traffic: Some(0.5), parked: Some(0.35), no_rain: true, cull_radius: Some(300.0) },
    Tier { name: "POTATO", modifier: Some("viper_fps_potato"), traffic: Some(0.25), parked: Some(0.1), no_rain: true, cull_radius: Some(200.0) },
];

pub const WORST: usize = TIERS.len() - 1;

pub fn tier_index(name: &str) -> Option<usize> {
    TIERS.iter().position(|t| t.name.eq_ignore_ascii_case(name))
}

/// Player overrides that win over the tier's values.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Overrides {
    pub traffic: Option<f32>,
    pub parked: Option<f32>,
    pub no_rain: bool,
    pub clear_weather: bool,
    /// Leave post-processing alone whatever the tier.
    pub keep_postfx: bool,
    pub cull: Option<bool>,
    pub cull_radius: Option<f32>,
}

/// What this mod has changed in the world, to undo exactly that.
/// A post-FX fade in progress: the modifier's strength goes from `from` to `to` over `dur_ms`,
/// then (when `to` is 0) the modifier is cleared.
#[derive(Clone, Copy, Debug)]
pub struct Fade {
    pub name: &'static str,
    pub from: f32,
    pub to: f32,
    pub start: u64,
    pub dur_ms: u64,
}

pub const FADE_MS: u64 = 1500;

#[derive(Default)]
pub struct Applied {
    pub modifier: Option<&'static str>,
    pub fade: Option<Fade>,
    pub traffic: Option<f32>,
    pub parked: Option<f32>,
    pub rain: bool,
    pub weather: bool,
    pub file: Option<DataFile>,
}

static BUILT_IN: &[u8] = include_bytes!("perf.xml");

impl Applied {
    /// Loads the tier modifiers once: `mods\viper_fps\perf.xml` if the player made one, else the
    /// built-in copy.
    fn ensure_loaded(&mut self, g: &Game<'_>) -> Result<()> {
        if self.file.is_some() {
            return Ok(());
        }
        let data: &'static [u8] = match g.read_mod_file("perf.xml") {
            Ok(v) if !v.is_empty() => {
                viper::log!("viper_fps: using mods\\viper_fps\\perf.xml ({} bytes)", v.len());
                alloc::boxed::Box::leak(v.into_boxed_slice())
            }
            _ => BUILT_IN,
        };
        self.file = Some(g.load_data_bytes(DataFileKind::TimecycleModifiers, "viper_fps_perf.xml", data)?);
        Ok(())
    }

    /// Drops and reloads the modifiers (after editing perf.xml).
    pub fn reload(&mut self, g: &Game<'_>) -> Result<()> {
        self.fade = None;
        if self.modifier.take().is_some() {
            g.clear_timecycle_modifier();
        }
        if let Some(f) = self.file.take() {
            g.unload_data_file(f);
        }
        self.ensure_loaded(g)
    }

    /// Makes the world match `tier` with `ov` on top; `scale` (0..1) further lowers traffic and
    /// parked density for a while (hitch damper, speed guard). With `smooth`, post-FX turning on
    /// or off fades over [`FADE_MS`] instead of popping. Changes only what differs from now.
    pub fn apply(&mut self, g: &Game<'_>, tier: &Tier, ov: &Overrides, scale: f32, smooth: bool) -> Result<()> {
        let now = g.now_ms();
        // Post-processing.
        let want_mod = if ov.keep_postfx { None } else { tier.modifier };
        if want_mod != self.modifier {
            match (self.modifier, want_mod) {
                (_, Some(name)) => {
                    self.ensure_loaded(g)?;
                    g.set_timecycle_modifier(name)?;
                    // From the game's look, fade the effects out gently; between two tiers the
                    // difference is small, so switch at once.
                    if smooth && self.modifier.is_none() {
                        let _ = g.set_timecycle_modifier_strength(0.0);
                        self.fade = Some(Fade { name, from: 0.0, to: 1.0, start: now, dur_ms: FADE_MS });
                    } else {
                        let _ = g.set_timecycle_modifier_strength(1.0);
                        self.fade = None;
                    }
                    self.modifier = Some(name);
                }
                (Some(old), None) => {
                    if smooth {
                        self.fade = Some(Fade { name: old, from: 1.0, to: 0.0, start: now, dur_ms: FADE_MS });
                    } else {
                        g.clear_timecycle_modifier();
                        self.fade = None;
                    }
                    self.modifier = None;
                }
                (None, None) => {}
            }
        }

        // Densities, scaled down while damping.
        let scale = scale.clamp(0.0, 1.0);
        let scaled = |d: Option<f32>| -> Option<f32> {
            match (d, scale < 0.999) {
                (Some(v), true) => Some(v * scale),
                (None, true) => Some(scale),
                (v, false) => v,
            }
        };
        let close = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(x), Some(y)) => (x - y).abs() < 0.02,
            (None, None) => true,
            _ => false,
        };
        let traffic = scaled(ov.traffic.or(tier.traffic));
        if !close(traffic, self.traffic) {
            g.set_traffic_density(traffic)?;
            self.traffic = traffic;
        }
        let parked = scaled(ov.parked.or(tier.parked));
        if !close(parked, self.parked) {
            g.set_parked_vehicle_density(parked)?;
            self.parked = parked;
        }

        // Rain particles and wet surfaces.
        let no_rain = ov.no_rain || tier.no_rain;
        if no_rain != self.rain {
            g.set_rain_level(if no_rain { Some(0.0) } else { None })?;
            self.rain = no_rain;
        }

        // Weather lock (clear skies are the cheapest to draw).
        if ov.clear_weather != self.weather {
            if ov.clear_weather {
                g.set_weather(weather::CLEAR)?;
            } else {
                g.clear_weather();
            }
            self.weather = ov.clear_weather;
        }
        Ok(())
    }

    /// Advances a post-FX fade. Call often (every hook call) while one runs.
    pub fn step_fade(&mut self, g: &Game<'_>) {
        let Some(f) = self.fade else { return };
        let t = (g.now_ms().saturating_sub(f.start) as f32 / f.dur_ms.max(1) as f32).clamp(0.0, 1.0);
        // Ease in-out, so the change has no visible edge.
        let e = t * t * (3.0 - 2.0 * t);
        let v = f.from + (f.to - f.from) * e;
        let _ = g.set_timecycle_modifier_strength(v);
        if t >= 1.0 {
            if f.to <= 0.0 && self.modifier.is_none() {
                g.clear_timecycle_modifier();
            }
            self.fade = None;
        }
    }

    /// Puts back the modifier if something (a mission, a cutscene ending) cleared it, but never
    /// fights another modifier that is active now.
    pub fn reassert(&mut self, g: &Game<'_>) {
        if self.fade.is_some() {
            return;
        }
        let Some(name) = self.modifier else { return };
        let ours = g.timecycle_modifier_index_of(name);
        match g.timecycle_modifier_index() {
            None => {
                if g.set_timecycle_modifier(name).is_ok() {
                    let _ = g.set_timecycle_modifier_strength(1.0);
                }
            }
            Some(i) if Some(i) == ours => {}
            Some(_) => {} // someone else's filter is up; leave it
        }
    }

    /// Undoes everything this mod changed.
    pub fn restore(&mut self, g: &Game<'_>) {
        let fading = self.fade.take().is_some();
        if self.modifier.take().is_some() || fading {
            g.clear_timecycle_modifier();
        }
        if self.traffic.take().is_some() {
            let _ = g.set_traffic_density(None);
        }
        if self.parked.take().is_some() {
            let _ = g.set_parked_vehicle_density(None);
        }
        if core::mem::take(&mut self.rain) {
            let _ = g.set_rain_level(None);
        }
        if core::mem::take(&mut self.weather) {
            g.clear_weather();
        }
        if let Some(f) = self.file.take() {
            g.unload_data_file(f);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiers_get_lighter() {
        assert_eq!(tier_index("medium"), Some(2));
        assert_eq!(tier_index("nope"), None);
        for w in TIERS.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            assert!(b.traffic.unwrap_or(1.0) <= a.traffic.unwrap_or(1.0));
            assert!(b.parked.unwrap_or(1.0) <= a.parked.unwrap_or(1.0));
        }
    }

    #[test]
    fn modifiers_exist_in_the_xml() {
        let xml = core::str::from_utf8(BUILT_IN).unwrap();
        for t in TIERS.iter().filter_map(|t| t.modifier) {
            assert!(xml.contains(&alloc::format!("name=\"{t}\"")), "{t}");
        }
    }
}
