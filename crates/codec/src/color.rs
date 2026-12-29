//! BT.709 color-space conversion helpers between BGRA, I420, NV12, and YUV444.
//!
//! Uses ITU-R BT.709 limited-range studio coefficients:
//! - Y  in [16, 235]
//! - Cb/Cr in [16, 240]

/// Converts packed BGRA (`width * height * 4`) to planar I420 (`Y`, `U`, `V`) using BT.709 limited range.
/// `width` and `height` must be even.
pub fn bgra_to_i420_bt709(
    bgra: &[u8],
    width: usize,
    height: usize,
    y_out: &mut Vec<u8>,
    u_out: &mut Vec<u8>,
    v_out: &mut Vec<u8>,
) {
    let y_len = width * height;
    let cw = width / 2;
    let ch = height / 2;
    let c_len = cw * ch;

    y_out.resize(y_len, 16);
    u_out.resize(c_len, 128);
    v_out.resize(c_len, 128);

    // Compute Y plane for every pixel
    for y in 0..height {
        let row_bgra = y * width * 4;
        let row_y = y * width;
        for x in 0..width {
            let p = row_bgra + x * 4;
            let b = i32::from(bgra[p]);
            let g = i32::from(bgra[p + 1]);
            let r = i32::from(bgra[p + 2]);
            // BT.709 limited range scaled by 256:
            // Y = ((47*R + 157*G + 16*B + 128) >> 8) + 16
            let y_val = ((47 * r + 157 * g + 16 * b + 128) >> 8) + 16;
            y_out[row_y + x] = y_val.clamp(16, 235) as u8;
        }
    }

    // Compute 2x2 box-averaged chroma (U, V) planes
    for cy in 0..ch {
        let y0 = cy * 2;
        let row0 = y0 * width * 4;
        let row1 = (y0 + 1) * width * 4;
        let c_row = cy * cw;
        for cx in 0..cw {
            let x0 = cx * 2 * 4;
            let x1 = (cx * 2 + 1) * 4;
            let b = (i32::from(bgra[row0 + x0])
                + i32::from(bgra[row0 + x1])
                + i32::from(bgra[row1 + x0])
                + i32::from(bgra[row1 + x1])
                + 2)
                >> 2;
            let g = (i32::from(bgra[row0 + x0 + 1])
                + i32::from(bgra[row0 + x1 + 1])
                + i32::from(bgra[row1 + x0 + 1])
                + i32::from(bgra[row1 + x1 + 1])
                + 2)
                >> 2;
            let r = (i32::from(bgra[row0 + x0 + 2])
                + i32::from(bgra[row0 + x1 + 2])
                + i32::from(bgra[row1 + x0 + 2])
                + i32::from(bgra[row1 + x1 + 2])
                + 2)
                >> 2;

            // BT.709 limited range chroma scaled by 256:
            // U = ((-26*R - 87*G + 112*B + 128) >> 8) + 128
            // V = ((112*R - 102*G - 10*B + 128) >> 8) + 128
            let u_val = ((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128;
            let v_val = ((112 * r - 102 * g - 10 * b + 128) >> 8) + 128;
            u_out[c_row + cx] = u_val.clamp(16, 240) as u8;
            v_out[c_row + cx] = v_val.clamp(16, 240) as u8;
        }
    }
}

/// Converts packed BGRA (`width * height * 4`) to full-chroma planar YUV444 (`Y`, `U`, `V`)
/// using BT.709 limited range. Preserves crisp 1px colored text edges.
#[must_use]
pub fn bgra_to_yuv444_bt709(
    bgra: &[u8],
    width: usize,
    height: usize,
) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let n = width * height;
    let mut y_out = vec![16u8; n];
    let mut u_out = vec![128u8; n];
    let mut v_out = vec![128u8; n];

    for i in 0..n {
        let p = i * 4;
        let b = i32::from(bgra[p]);
        let g = i32::from(bgra[p + 1]);
        let r = i32::from(bgra[p + 2]);
        y_out[i] = (((47 * r + 157 * g + 16 * b + 128) >> 8) + 16).clamp(16, 235) as u8;
        u_out[i] = (((-26 * r - 87 * g + 112 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
        v_out[i] = (((112 * r - 102 * g - 10 * b + 128) >> 8) + 128).clamp(16, 240) as u8;
    }

    (y_out, u_out, v_out)
}

/// Packs strided planar I420 (as returned by OpenH264 decoder) into tightly-packed NV12
/// (`y_plane`: `width * height`, `uv_plane`: `(width / 2) * (height / 2) * 2`).
#[must_use]
pub fn strided_i420_to_nv12(
    y_src: &[u8],
    u_src: &[u8],
    v_src: &[u8],
    (y_stride, u_stride, v_stride): (usize, usize, usize),
    width: usize,
    height: usize,
) -> (Vec<u8>, Vec<u8>) {
    let mut y_plane = Vec::with_capacity(width * height);
    for row in 0..height {
        let start = row * y_stride;
        y_plane.extend_from_slice(&y_src[start..start + width]);
    }

    let cw = width / 2;
    let ch = height / 2;
    let mut uv_plane = Vec::with_capacity(cw * ch * 2);
    for row in 0..ch {
        let u_row = &u_src[row * u_stride..row * u_stride + cw];
        let v_row = &v_src[row * v_stride..row * v_stride + cw];
        for col in 0..cw {
            uv_plane.push(u_row[col]);
            uv_plane.push(v_row[col]);
        }
    }

    (y_plane, uv_plane)
}

/// Reference BT.709 limited-range NV12 -> RGBA conversion (used in unit tests to verify
/// end-to-end visual fidelity against the WGSL GPU shader).
#[must_use]
pub fn nv12_to_rgba_bt709(y_plane: &[u8], uv_plane: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut rgba = vec![255u8; width * height * 4];
    let cw = width / 2;
    for y in 0..height {
        let cy = y / 2;
        for x in 0..width {
            let cx = x / 2;
            let yv = (f32::from(y_plane[y * width + x]) - 16.0) * (255.0 / 219.0);
            let uv_idx = (cy * cw + cx) * 2;
            let u = (f32::from(uv_plane[uv_idx]) - 128.0) * (255.0 / 224.0);
            let v = (f32::from(uv_plane[uv_idx + 1]) - 128.0) * (255.0 / 224.0);

            let r = (yv + 1.5748 * v).round().clamp(0.0, 255.0) as u8;
            let g = (yv - 0.1873 * u - 0.4681 * v).round().clamp(0.0, 255.0) as u8;
            let b = (yv + 1.8556 * u).round().clamp(0.0, 255.0) as u8;

            let out = (y * width + x) * 4;
            rgba[out] = r;
            rgba[out + 1] = g;
            rgba[out + 2] = b;
            rgba[out + 3] = 255;
        }
    }
    rgba
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bt709_bgra_to_i420_to_nv12_to_rgba_roundtrip_accuracy() {
        // 4x4 pure red, green, blue, white blocks (2x2 each) so 4:2:0 subsampling is exact.
        let w = 4usize;
        let h = 4usize;
        let mut bgra = vec![0u8; w * h * 4];
        let mut set_block = |bx: usize, by: usize, r: u8, g: u8, b: u8| {
            for dy in 0..2 {
                for dx in 0..2 {
                    let idx = ((by + dy) * w + (bx + dx)) * 4;
                    bgra[idx] = b;
                    bgra[idx + 1] = g;
                    bgra[idx + 2] = r;
                    bgra[idx + 3] = 255;
                }
            }
        };
        set_block(0, 0, 220, 40, 40);
        set_block(2, 0, 40, 210, 40);
        set_block(0, 2, 40, 80, 220);
        set_block(2, 2, 235, 235, 235);

        let (mut y, mut u, mut v) = (Vec::new(), Vec::new(), Vec::new());
        bgra_to_i420_bt709(&bgra, w, h, &mut y, &mut u, &mut v);
        let (nv_y, nv_uv) = strided_i420_to_nv12(&y, &u, &v, (w, w / 2, w / 2), w, h);
        let rgba = nv12_to_rgba_bt709(&nv_y, &nv_uv, w, h);

        for i in 0..(w * h) {
            let orig_b = i32::from(bgra[i * 4]);
            let orig_g = i32::from(bgra[i * 4 + 1]);
            let orig_r = i32::from(bgra[i * 4 + 2]);
            let out_r = i32::from(rgba[i * 4]);
            let out_g = i32::from(rgba[i * 4 + 1]);
            let out_b = i32::from(rgba[i * 4 + 2]);
            assert!(
                (orig_r - out_r).abs() <= 6,
                "R mismatch at {i}: {orig_r} vs {out_r}"
            );
            assert!(
                (orig_g - out_g).abs() <= 6,
                "G mismatch at {i}: {orig_g} vs {out_g}"
            );
            assert!(
                (orig_b - out_b).abs() <= 6,
                "B mismatch at {i}: {orig_b} vs {out_b}"
            );
        }
    }
}
