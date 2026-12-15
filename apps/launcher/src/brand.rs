// The same slanted monogram is used by the window, sidebar and PE resource.
pub fn pixels(n: usize) -> Vec<u8> {
    let mut image = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let mut sum = [0u32; 4];
            for i in 0..4 {
                for j in 0..4 {
                    let px = ((x * 4 + i) as f32 + 0.5) * 16. / n as f32;
                    let py = ((y * 4 + j) as f32 + 0.5) * 16. / n as f32;
                    let dx = (px - 32.).abs() - 19.;
                    let dy = (py - 32.).abs() - 19.;
                    let sx = px + 0.19 * (py - 32.);
                    let inside = dx.max(0.).powi(2) + dy.max(0.).powi(2) <= 169.;
                    let rail = (10.0..16.).contains(&sx) && (15.0..49.).contains(&py);
                    let spine = (20.0..28.).contains(&sx) && (15.0..49.).contains(&py);
                    let bowl = (28.0..51.).contains(&sx)
                        && (15.0..36.).contains(&py)
                        && (py < 22.5 || py > 29. || sx > 43.)
                        && sx < 51. - (py - 25.5).abs().max(5.) + 5.;
                    let leg =
                        py >= 35. && py < 49. && (32.0..42.).contains(&(sx - (py - 35.) * 0.88));
                    let color = if !inside {
                        [0, 0, 0, 0]
                    } else if rail || leg {
                        [242, 82, 124, 255]
                    } else if spine || bowl {
                        [244, 243, 254, 255]
                    } else {
                        [28 + (px as u32 / 5), 24, 43 + (px as u32 / 4), 255]
                    };
                    for k in 0..4 {
                        sum[k] += color[k];
                    }
                }
            }
            image.extend(sum.map(|x| (x / 16) as u8));
        }
    }
    image
}
