//! How large a session's picture draws.

/// A picture's size, `natural`, made smaller to fit within `most`, keeping its shape, and
/// never larger than its own.
pub fn fit(natural: (f32, f32), most: (f32, f32)) -> (f32, f32) {
    let (width, height) = natural;
    let scale = (most.0 / width).min(most.1 / height).clamp(0., 1.);
    (width * scale, height * scale)
}

#[cfg(test)]
mod tests {
    use super::fit;

    /// The size to a hundredth of a pixel.
    fn fitted(natural: (f32, f32), most: (f32, f32)) -> (f32, f32) {
        let (width, height) = fit(natural, most);
        (
            (width * 100.).round() / 100.,
            (height * 100.).round() / 100.,
        )
    }

    #[test]
    fn a_picture_shrinks_to_its_room_and_never_grows() {
        let room = (940., 600.);
        assert_eq!(fitted((420., 220.), room), (420., 220.), "its own size");
        assert_eq!(fitted((1400., 320.), room), (940., 214.86), "wide");
        assert_eq!(fitted((260., 900.), room), (173.33, 600.), "tall");
        assert_eq!(fitted((2000., 2000.), room), (600., 600.), "both");
        assert_eq!(
            fitted((300., 200.), (-12., 400.)),
            (0., 0.),
            "a pane too narrow"
        );
    }
}
