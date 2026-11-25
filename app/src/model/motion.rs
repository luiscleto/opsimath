//! How the dots beside "is writing" brighten in turn.

/// How bright a dot is at its dimmest, as a share of its brightest.
pub const DIMMEST: f32 = 0.3;

/// How bright dot `index` of `count` is at `delta` of the loop, from 0 to 1: each is
/// brightest at the middle of its own share of the loop and fades out over a share on
/// either side, easing in and out, so the brightness passes along the dots as a wave.
pub fn wave(delta: f32, index: usize, count: usize) -> f32 {
    let share = 1. / count as f32;
    let middle = (index as f32 + 0.5) * share;
    let off = (delta - middle + 0.5).rem_euclid(1.) - 0.5;
    let rise = (1. - off.abs() / share).max(0.);
    let eased = rise * rise * (3. - 2. * rise);
    DIMMEST + (1. - DIMMEST) * eased
}

#[cfg(test)]
mod tests {
    use super::{DIMMEST, wave};

    #[test]
    fn each_dot_brightens_in_turn_and_dims_again() {
        for index in 0..3 {
            let peak = (index as f32 + 0.5) / 3.;
            let brightest = wave(peak, index, 3);
            assert!((brightest - 1.).abs() < 1e-4, "dot {index} peaks at {peak}");
            for other in (0..3).filter(|other| *other != index) {
                assert!(
                    wave(peak, other, 3) < brightest,
                    "only dot {index} is brightest"
                );
            }
        }
        for step in 0..=100 {
            let delta = step as f32 / 100.;
            for index in 0..3 {
                let brightness = wave(delta, index, 3);
                assert!((DIMMEST..=1.).contains(&brightness), "{brightness}");
            }
        }
        assert!(
            (wave(0., 1, 3) - wave(1., 1, 3)).abs() < 1e-4,
            "the loop has no seam"
        );
        assert!(
            (wave(0.5, 0, 3) - wave(0.51, 0, 3)).abs() < 0.05,
            "it changes gently"
        );
    }
}
