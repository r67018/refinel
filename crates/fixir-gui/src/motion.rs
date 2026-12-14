use std::collections::HashMap;
use std::f32::consts::TAU;

/// SwiftUI-equivalent spring parameters: natural response period (seconds) and damping fraction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringSpec {
    pub response: f32,
    pub damping_fraction: f32,
}

impl SpringSpec {
    /// Matches SwiftUI `.spring(response: 0.32, dampingFraction: 0.82)`.
    pub const fn swiftui_default() -> Self {
        Self {
            response: 0.32,
            damping_fraction: 0.82,
        }
    }

    /// Matches SwiftUI `.snappy(duration: 0.25)`.
    pub const fn snappy() -> Self {
        Self {
            response: 0.25,
            damping_fraction: 0.88,
        }
    }

    /// Smooth entrance spring for popovers and comparison workspace.
    pub const fn gentle() -> Self {
        Self {
            response: 0.34,
            damping_fraction: 0.86,
        }
    }

    /// Crisp micro-interaction spring for hover blends, button press scale, and slider knob radius.
    pub const fn interactive() -> Self {
        Self {
            response: 0.18,
            damping_fraction: 0.84,
        }
    }
}

/// Damped harmonic oscillator matching SwiftUI's continuous spring physics.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringValue {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub spec: SpringSpec,
}

impl SpringValue {
    const POSITION_EPSILON: f32 = 0.0008;
    const VELOCITY_EPSILON: f32 = 0.002;

    pub fn new(initial: f32, spec: SpringSpec) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            spec,
        }
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn snap_to(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() <= Self::POSITION_EPSILON
            && self.velocity.abs() <= Self::VELOCITY_EPSILON
    }

    /// Advances the spring by `dt` seconds using an exact analytical damped harmonic solution.
    /// Returns `true` if still animating, `false` once settled at `target`.
    pub fn step(&mut self, dt: f32) -> bool {
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return false;
        }

        let dt = dt.clamp(0.0, 0.05);
        if dt <= 0.0 {
            return true;
        }

        let response = self.spec.response.max(0.02);
        let zeta = self.spec.damping_fraction.max(0.05);
        let omega = TAU / response;

        let x0 = self.value - self.target;
        let v0 = self.velocity;

        let (x_next, v_next) = if (zeta - 1.0).abs() < 1e-4 {
            // Critically damped
            let exp = (-omega * dt).exp();
            let c1 = x0;
            let c2 = v0 + omega * x0;
            let x = (c1 + c2 * dt) * exp;
            let v = (c2 - omega * (c1 + c2 * dt)) * exp;
            (x, v)
        } else if zeta < 1.0 {
            // Underdamped
            let omega_d = omega * (1.0 - zeta * zeta).sqrt();
            let exp = (-zeta * omega * dt).exp();
            let c1 = x0;
            let c2 = (v0 + zeta * omega * x0) / omega_d;
            let cos = (omega_d * dt).cos();
            let sin = (omega_d * dt).sin();
            let x = exp * (c1 * cos + c2 * sin);
            let v = exp
                * ((-zeta * omega * c1 + omega_d * c2) * cos
                    + (-zeta * omega * c2 - omega_d * c1) * sin);
            (x, v)
        } else {
            // Overdamped
            let root = (zeta * zeta - 1.0).sqrt();
            let r1 = -omega * (zeta - root);
            let r2 = -omega * (zeta + root);
            let denom = r1 - r2;
            let c1 = (v0 - r2 * x0) / denom;
            let c2 = (r1 * x0 - v0) / denom;
            let e1 = (r1 * dt).exp();
            let e2 = (r2 * dt).exp();
            let x = c1 * e1 + c2 * e2;
            let v = c1 * r1 * e1 + c2 * r2 * e2;
            (x, v)
        };

        self.value = self.target + x_next;
        self.velocity = v_next;

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            false
        } else {
            true
        }
    }
}

/// Keyed spring store that runs transitions at 60-120fps and halts repaints once settled (0% idle CPU).
#[derive(Debug, Default)]
pub struct MotionStore {
    springs: HashMap<String, SpringValue>,
    any_active: bool,
}

impl MotionStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// Steps every tracked spring once per frame.
    pub fn begin_frame(&mut self, dt: f32) {
        let mut active = false;
        for spring in self.springs.values_mut() {
            if spring.step(dt) {
                active = true;
            }
        }
        self.any_active = active;
    }

    /// Animates a keyed value toward `target`. Initializes at `target` on first observation.
    pub fn animate(&mut self, key: &str, target: f32, spec: SpringSpec) -> f32 {
        let spring = self.springs.entry(key.to_string()).or_insert_with(|| {
            SpringValue::new(target, spec)
        });
        spring.spec = spec;
        if (spring.target - target).abs() > 1e-5 {
            spring.set_target(target);
        }
        if !spring.is_settled() {
            self.any_active = true;
        }
        spring.value
    }

    /// Animates a keyed entrance value starting at `initial` on first creation toward `target`.
    pub fn animate_from(&mut self, key: &str, initial: f32, target: f32, spec: SpringSpec) -> f32 {
        let spring = self.springs.entry(key.to_string()).or_insert_with(|| {
            let mut s = SpringValue::new(initial, spec);
            s.set_target(target);
            s
        });
        spring.spec = spec;
        if (spring.target - target).abs() > 1e-5 {
            spring.set_target(target);
        }
        if !spring.is_settled() {
            self.any_active = true;
        }
        spring.value
    }

    /// Removes a keyed spring so the next entrance animation replays cleanly from its initial state.
    pub fn reset(&mut self, key: &str) {
        self.springs.remove(key);
    }

    /// Removes all springs whose keys start with `prefix`.
    pub fn reset_prefix(&mut self, prefix: &str) {
        self.springs.retain(|k, _| !k.starts_with(prefix));
    }

    /// Returns `true` while any spring is in motion and needs another frame.
    pub fn should_repaint(&self) -> bool {
        self.any_active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_converges_smoothly_to_target() {
        let mut spring = SpringValue::new(0.0, SpringSpec::swiftui_default());
        spring.set_target(1.0);

        let mut steps = 0;
        let mut peak = 0.0_f32;
        while spring.step(1.0 / 60.0) && steps < 300 {
            steps += 1;
            if spring.value > peak {
                peak = spring.value;
            }
        }

        assert!(steps > 10 && steps < 180, "expected smooth convergence, took {steps} steps");
        assert!((spring.value - 1.0).abs() < 1e-4);
        assert_eq!(spring.velocity, 0.0);
        assert!(spring.is_settled());
        // With dampingFraction 0.82 (slightly underdamped), slight smooth overshoot is expected.
        assert!((1.0..1.05).contains(&peak), "unexpected peak overshoot: {peak}");
    }

    #[test]
    fn snappy_spring_settles_faster_than_default() {
        let mut snappy = SpringValue::new(0.0, SpringSpec::snappy());
        snappy.set_target(1.0);
        let mut default = SpringValue::new(0.0, SpringSpec::swiftui_default());
        default.set_target(1.0);

        let mut snappy_steps = 0;
        while snappy.step(1.0 / 60.0) && snappy_steps < 300 {
            snappy_steps += 1;
        }
        let mut default_steps = 0;
        while default.step(1.0 / 60.0) && default_steps < 300 {
            default_steps += 1;
        }

        assert!(snappy_steps < default_steps);
        assert!(snappy.is_settled());
        assert!(default.is_settled());
    }

    #[test]
    fn motion_store_stops_repainting_once_settled() {
        let mut store = MotionStore::new();
        let start = store.animate_from("popover", 0.0, 1.0, SpringSpec::snappy());
        assert_eq!(start, 0.0);
        assert!(store.should_repaint());

        for _ in 0..240 {
            store.begin_frame(1.0 / 60.0);
            if !store.should_repaint() {
                break;
            }
        }

        assert!(!store.should_repaint());
        let final_val = store.animate("popover", 1.0, SpringSpec::snappy());
        assert!((final_val - 1.0).abs() < 1e-4);
    }
}
