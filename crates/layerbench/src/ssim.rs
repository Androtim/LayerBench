//! Structural Similarity Index (SSIM) computation using integral images over 8x8 windows.

/// Computes mean RGB Structural Similarity Index (Wang et al. 2004) over 8x8 sliding windows.
///
/// Both images must be `width * height * 4` RGBA8 bytes. Returns a value in `[-1.0, 1.0]`
/// where `1.0` indicates identical images.
pub fn compute_rgba_ssim(width: u32, height: u32, a: &[u8], b: &[u8]) -> f64 {
    let w = width as usize;
    let h = height as usize;
    assert_eq!(a.len(), w * h * 4);
    assert_eq!(b.len(), w * h * 4);
    if w < 8 || h < 8 {
        return 0.0;
    }

    let c1 = (0.01f64 * 255.0).powi(2);
    let c2 = (0.03f64 * 255.0).powi(2);
    let win = 8usize;
    let inv_n = 1.0 / ((win * win) as f64);

    let stride = w + 1;
    let total = (h + 1) * stride;
    let mut sum_a = vec![0.0f64; total];
    let mut sum_b = vec![0.0f64; total];
    let mut sum_aa = vec![0.0f64; total];
    let mut sum_bb = vec![0.0f64; total];
    let mut sum_ab = vec![0.0f64; total];

    let mut channel_ssim_sum = 0.0f64;
    for ch in 0..3usize {
        sum_a.fill(0.0);
        sum_b.fill(0.0);
        sum_aa.fill(0.0);
        sum_bb.fill(0.0);
        sum_ab.fill(0.0);

        for y in 0..h {
            let mut row_a = 0.0;
            let mut row_b = 0.0;
            let mut row_aa = 0.0;
            let mut row_bb = 0.0;
            let mut row_ab = 0.0;
            let dst_row = (y + 1) * stride;
            let prev_row = y * stride;
            for x in 0..w {
                let idx = (y * w + x) * 4 + ch;
                let va = a[idx] as f64;
                let vb = b[idx] as f64;
                row_a += va;
                row_b += vb;
                row_aa += va * va;
                row_bb += vb * vb;
                row_ab += va * vb;

                let d = dst_row + x + 1;
                let p = prev_row + x + 1;
                sum_a[d] = sum_a[p] + row_a;
                sum_b[d] = sum_b[p] + row_b;
                sum_aa[d] = sum_aa[p] + row_aa;
                sum_bb[d] = sum_bb[p] + row_bb;
                sum_ab[d] = sum_ab[p] + row_ab;
            }
        }

        let box_sum = |sat: &[f64], x0: usize, y0: usize| -> f64 {
            let x1 = x0 + win;
            let y1 = y0 + win;
            sat[y1 * stride + x1] - sat[y0 * stride + x1] - sat[y1 * stride + x0]
                + sat[y0 * stride + x0]
        };

        let mut win_sum = 0.0;
        let count_x = w - win + 1;
        let count_y = h - win + 1;
        for y0 in 0..count_y {
            for x0 in 0..count_x {
                let mu_a = box_sum(&sum_a, x0, y0) * inv_n;
                let mu_b = box_sum(&sum_b, x0, y0) * inv_n;
                let var_a = (box_sum(&sum_aa, x0, y0) * inv_n - mu_a * mu_a).max(0.0);
                let var_b = (box_sum(&sum_bb, x0, y0) * inv_n - mu_b * mu_b).max(0.0);
                let cov_ab = box_sum(&sum_ab, x0, y0) * inv_n - mu_a * mu_b;

                let num = (2.0 * mu_a * mu_b + c1) * (2.0 * cov_ab + c2);
                let den = (mu_a * mu_a + mu_b * mu_b + c1) * (var_a + var_b + c2);
                win_sum += num / den;
            }
        }
        channel_ssim_sum += win_sum / ((count_x * count_y) as f64);
    }

    channel_ssim_sum / 3.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssim_identity_and_inversion() {
        let mut a = vec![0u8; 32 * 32 * 4];
        let mut b = vec![0u8; 32 * 32 * 4];
        for y in 0..32 {
            for x in 0..32 {
                let i = (y * 32 + x) * 4;
                a[i] = (x * 7) as u8;
                a[i + 1] = (y * 7) as u8;
                a[i + 2] = 120;
                a[i + 3] = 255;

                b[i] = 255 - a[i];
                b[i + 1] = 255 - a[i + 1];
                b[i + 2] = 255 - a[i + 2];
                b[i + 3] = 255;
            }
        }
        assert!((compute_rgba_ssim(32, 32, &a, &a) - 1.0).abs() < 1e-9);
        assert!(compute_rgba_ssim(32, 32, &a, &b) < 0.1);
    }
}
