use image::{ImageFormat, RgbaImage};
use rayon::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(default)]
pub struct ComicOptions {
    pub right_to_left: bool,
    pub auto_dual: bool,
    pub shadow: bool,
    pub deblock: bool,
    pub auto_levels: bool,
    pub sharpen: bool,
}

impl ComicOptions {
    pub fn filters(self) -> (bool, bool, bool) {
        (self.deblock, self.auto_levels, self.sharpen)
    }

    pub fn prepare_page(self, page: &mut RgbaImage, format: ImageFormat) {
        if self.deblock && format == ImageFormat::Jpeg {
            with_filter_pool(|| deblock(page));
        }
    }

    pub fn render(self, source: &RgbaImage, display_size: Option<[u32; 2]>) -> RgbaImage {
        let Some([width, height]) = display_size else {
            let page = source.clone();
            return if page.width().max(page.height()) > 2560 {
                image::DynamicImage::ImageRgba8(page)
                    .thumbnail(2560, 2560)
                    .into_rgba8()
            } else {
                page
            };
        };
        let mut page = resize_for_display(source, width, height);
        if self.auto_levels || self.sharpen {
            with_filter_pool(|| {
                if self.auto_levels {
                    clean_paper(&mut page);
                }
                if self.sharpen {
                    adaptive_sharpen(&mut page);
                }
            });
        }
        page
    }
}

fn resize_for_display(source: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if source.dimensions() == (width, height) {
        return source.clone();
    }
    let mut dest = RgbaImage::new(width, height);
    let options = fast_image_resize::ResizeOptions::new();
    if fast_image_resize::Resizer::new()
        .resize(source, &mut dest, &options)
        .is_ok()
    {
        dest
    } else {
        image::imageops::resize(source, width, height, image::imageops::FilterType::Lanczos3)
    }
}

fn with_filter_pool<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    static WORKERS: std::sync::OnceLock<Option<rayon::ThreadPool>> = std::sync::OnceLock::new();
    let pool = WORKERS.get_or_init(|| {
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(8);
        rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .thread_name(|i| format!("comic-filter-{i}"))
            .build()
            .ok()
    });
    match pool {
        Some(pool) => pool.install(work),
        None => work(),
    }
}

fn deblock(page: &mut RgbaImage) {
    let (width, height) = (page.width() as usize, page.height() as usize);
    if width == 0 || height == 0 {
        return;
    }
    let stride = width * 4;
    let pixels: &mut [u8] = page;
    // Process vertical boundaries by row, then horizontal boundaries in disjoint bands.
    pixels.par_chunks_exact_mut(stride).for_each(|row| {
        for edge in (8..width.saturating_sub(1)).step_by(8) {
            let (left, right) = row.split_at_mut(edge * 4);
            let (outer_left, left) = left[edge * 4 - 8..].split_at_mut(4);
            let (right, outer_right) = right[..8].split_at_mut(4);
            smooth_boundary(outer_left, left, right, outer_right);
        }
    });
    if height < 10 {
        return;
    }
    pixels[6 * stride..]
        .par_chunks_mut(8 * stride)
        .for_each(|band| {
            if band.len() < 4 * stride {
                return;
            }
            let (outer_left, band) = band.split_at_mut(stride);
            let (left, band) = band.split_at_mut(stride);
            let (right, outer_right) = band.split_at_mut(stride);
            for (((a, b), c), d) in outer_left
                .chunks_exact(4)
                .zip(left.chunks_exact_mut(4))
                .zip(right.chunks_exact_mut(4))
                .zip(outer_right.chunks_exact(4))
            {
                smooth_boundary(a, b, c, d);
            }
        });
}

fn smooth_boundary(outer_a: &[u8], a: &mut [u8], b: &mut [u8], outer_b: &[u8]) {
    let (la, lb) = (luminance(a), luminance(b));
    let jump = (la - lb).abs();
    if !(3.0..=26.0).contains(&jump)
        || (luminance(outer_a) - la)
            .abs()
            .max((luminance(outer_b) - lb).abs())
            > jump * 0.65
    {
        return;
    }
    for ch in 0..3 {
        let (u, v) = (i16::from(a[ch]), i16::from(b[ch]));
        let delta = ((v - u) / 4).clamp(-7, 7);
        a[ch] = (u + delta) as u8;
        b[ch] = (v - delta) as u8;
    }
}

// Estimate scanned paper and ink levels.
fn clean_paper(page: &mut RgbaImage) {
    let (width, height) = page.dimensions();
    let step = if u64::from(width) * u64::from(height) > 1_000_000 {
        2
    } else {
        1
    };
    if width == 0 || height == 0 {
        return;
    }
    let stride = width as usize * 4;
    let bucket = |p: &[u8]| {
        (usize::from(p[0] >> 3) << 10) | (usize::from(p[1] >> 3) << 5) | usize::from(p[2] >> 3)
    };
    let mean = |c: [u32; 3]| (c[0] + c[1] + c[2]) / 3;
    let chroma = |c: [u32; 3]| c.into_iter().max().unwrap() - c.into_iter().min().unwrap();
    let mut hist = [0_u32; 256];
    let mut colors = vec![0_u32; 32 * 32 * 32];
    for p in sampled_pixels(page.as_raw(), stride, step) {
        hist[mean([p[0].into(), p[1].into(), p[2].into()]) as usize] += 1;
        colors[bucket(p)] += 1;
    }
    let count: u32 = hist.iter().sum();
    if count == 0 {
        return;
    }
    let percentile = |fraction: f64| {
        let target = (f64::from(count) * fraction) as u32;
        let mut accumulated = 0;
        hist.iter()
            .position(|n| {
                accumulated += n;
                accumulated > target
            })
            .unwrap_or(255) as u32
    };
    let top = percentile(0.98);
    let black = percentile(0.005);
    let mut paper_bin = None;
    let mut best_count = 0;
    for (bin, &n) in colors.iter().enumerate() {
        let rgb = [
            (bin >> 10) as u32,
            ((bin >> 5) & 31) as u32,
            (bin & 31) as u32,
        ]
        .map(|v| v * 8 + 4);
        if n > best_count && mean(rgb) >= 150 && chroma(rgb) <= 70 {
            best_count = n;
            paper_bin = Some(bin);
        }
    }
    let white = if let Some(bin) = paper_bin.filter(|_| best_count * 50 >= count) {
        let mut sum = [0_u32; 3];
        for p in sampled_pixels(page.as_raw(), stride, step).filter(|p| bucket(p) == bin) {
            for c in 0..3 {
                sum[c] += u32::from(p[c]);
            }
        }
        sum.map(|v| v / best_count)
    } else {
        [top; 3]
    };
    if mean(white) >= 238 && chroma(white) <= 10 && black <= 30 {
        return;
    }

    let black = black.min(35) as i32;
    let lut = white.map(|white| {
        let range = (white.max(150) as i32 - black).max(32);
        std::array::from_fn::<_, 256, _>(|v| {
            (((v as i32 - black) * 255 / range).clamp(0, 255)) as u8
        })
    });
    page.as_flat_samples_mut()
        .samples
        .par_chunks_exact_mut(4)
        .for_each(|pixel| {
            for c in 0..3 {
                pixel[c] = lut[c][usize::from(pixel[c])];
            }
        });
}

fn sampled_pixels(data: &[u8], stride: usize, step: usize) -> impl Iterator<Item = &[u8]> {
    data.chunks_exact(stride)
        .step_by(step)
        .flat_map(move |row| row.chunks_exact(4).step_by(step))
}

fn luminance(pixel: &[u8]) -> f32 {
    0.299 * f32::from(pixel[0]) + 0.587 * f32::from(pixel[1]) + 0.114 * f32::from(pixel[2])
}

fn unit(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

struct Grid {
    w: usize,
    h: usize,
}

impl Grid {
    fn control_map<const N: usize>(
        &self,
        fields: [Vec<f32>; N],
        sigma: f32,
        combine: impl Fn(usize, [f32; N]) -> f32 + Sync,
    ) -> Vec<f32> {
        if self.w < 32 || self.h < 32 {
            let maps = fields.map(|field| self.gaussian(&field, sigma));
            return (0..self.w * self.h)
                .into_par_iter()
                .map(|i| combine(i, std::array::from_fn(|channel| maps[channel][i])))
                .collect();
        }
        // Wide blurs target smooth control maps. Combine their interpolated
        // values without materializing a full-sized buffer for each map.
        let small = Self {
            w: self.w.div_ceil(2),
            h: self.h.div_ceil(2),
        };
        let maps = fields.map(|field| {
            let mut down = vec![0.0; small.w * small.h];
            down.par_chunks_exact_mut(small.w)
                .enumerate()
                .for_each(|(y, row)| {
                    let (ay, by) = (2 * y, (2 * y + 1).min(self.h - 1));
                    for (x, pixel) in row.iter_mut().enumerate() {
                        let (ax, bx) = (2 * x, (2 * x + 1).min(self.w - 1));
                        *pixel = 0.25
                            * (field[ay * self.w + ax]
                                + field[ay * self.w + bx]
                                + field[by * self.w + ax]
                                + field[by * self.w + bx]);
                    }
                });
            small.gaussian(&down, (sigma * sigma - 0.25).sqrt() * 0.5)
        });
        let coordinate = |v: usize, size: usize| {
            let f = (v as f32 + 0.5) * 0.5 - 0.5;
            let low = f.floor() as isize;
            (
                low.clamp(0, size as isize - 1) as usize,
                (low + 1).clamp(0, size as isize - 1) as usize,
                f - low as f32,
            )
        };
        let columns: Vec<_> = (0..self.w).map(|x| coordinate(x, small.w)).collect();
        let mut output = vec![0.0; self.w * self.h];
        output
            .par_chunks_exact_mut(self.w)
            .enumerate()
            .for_each(|(y, row)| {
                let (a, b, t) = coordinate(y, small.h);
                let upper = maps
                    .each_ref()
                    .map(|map| &map[a * small.w..(a + 1) * small.w]);
                let lower = maps
                    .each_ref()
                    .map(|map| &map[b * small.w..(b + 1) * small.w]);
                for (x, (pixel, &(l, r, s))) in row.iter_mut().zip(&columns).enumerate() {
                    let values = std::array::from_fn(|c| {
                        let top = upper[c][l] * (1.0 - s) + upper[c][r] * s;
                        let bottom = lower[c][l] * (1.0 - s) + lower[c][r] * s;
                        top * (1.0 - t) + bottom * t
                    });
                    *pixel = combine(y * self.w + x, values);
                }
            });
        output
    }

    fn gaussian(&self, input: &[f32], sigma: f32) -> Vec<f32> {
        let radius = (4.0 * sigma).round().max(1.0) as isize;
        let mut weights: Vec<_> = (-radius..=radius)
            .map(|d| (-0.5 * (d * d) as f32 / (sigma * sigma)).exp())
            .collect();
        let sum: f32 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w /= sum);
        let reflect = |value: isize, n: usize| {
            let period = 2 * n as isize;
            let i = value.rem_euclid(period);
            (if i < n as isize { i } else { period - 1 - i }) as usize
        };
        let edge = radius as usize;
        let start = edge.min(self.w);
        let end = self.w.saturating_sub(edge).max(start);
        let mut temp = vec![0.0; input.len()];
        temp.par_chunks_exact_mut(self.w)
            .zip(input.par_chunks_exact(self.w))
            .for_each(|(dest, row)| {
                for (offset, &weight) in weights.iter().enumerate() {
                    let first = start.saturating_sub(edge) + offset;
                    if start < end {
                        let source = &row[first..first + end - start];
                        for (pixel, &sample) in dest[start..end].iter_mut().zip(source) {
                            *pixel += weight * sample;
                        }
                    }
                    let shift = offset as isize - radius;
                    for x in (0..start).chain(end..self.w) {
                        dest[x] += weight * row[reflect(x as isize + shift, self.w)];
                    }
                }
            });
        let mut output = vec![0.0; input.len()];
        output
            .par_chunks_exact_mut(self.w)
            .enumerate()
            .for_each(|(y, row)| {
                for (d, &weight) in (-radius..=radius).zip(&weights) {
                    let start = reflect(y as isize + d, self.h) * self.w;
                    for (pixel, source) in row.iter_mut().zip(&temp[start..start + self.w]) {
                        *pixel += weight * source;
                    }
                }
            });
        output
    }

    fn extrema(
        &self,
        input: &[f32],
        radius: usize,
        select: impl Fn(f32, f32) -> f32 + Copy + Sync,
    ) -> Vec<f32> {
        let start = radius.min(self.w);
        let end = self.w.saturating_sub(radius).max(start);
        let mut temp = input.to_vec();
        temp.par_chunks_exact_mut(self.w)
            .zip(input.par_chunks_exact(self.w))
            .for_each(|(dest, row)| {
                for x in (0..start).chain(end..self.w) {
                    let a = x.saturating_sub(radius);
                    let b = (x + radius).min(self.w - 1);
                    dest[x] = row[a..=b].iter().copied().reduce(select).unwrap();
                }
                if start < end {
                    dest[start..end].copy_from_slice(&row[..end - start]);
                    for offset in 1..=2 * radius {
                        for (pixel, &sample) in dest[start..end]
                            .iter_mut()
                            .zip(&row[offset..offset + end - start])
                        {
                            *pixel = select(*pixel, sample);
                        }
                    }
                }
            });
        let mut output = vec![0.0; input.len()];
        output
            .par_chunks_exact_mut(self.w)
            .enumerate()
            .for_each(|(y, row)| {
                let a = y.saturating_sub(radius);
                let b = (y + radius).min(self.h - 1);
                row.copy_from_slice(&temp[a * self.w..(a + 1) * self.w]);
                for source in temp[(a + 1) * self.w..(b + 1) * self.w].chunks_exact(self.w) {
                    for (p, &s) in row.iter_mut().zip(source) {
                        *p = select(*p, s);
                    }
                }
            });
        output
    }
}

fn adaptive_sharpen(page: &mut RgbaImage) {
    let grid = Grid {
        w: page.width() as usize,
        h: page.height() as usize,
    };
    if grid.w < 2 || grid.h < 2 {
        return;
    }
    let y: Vec<_> = page.as_raw().par_chunks_exact(4).map(luminance).collect();
    let lo = grid.extrema(&y, 1, f32::min);
    let guard = halftone_guard(&grid, &y, &lo);
    let blur = blur_excess(&grid, &y);
    let details = [0.6, 0.9, 1.3].map(|sigma| grid.gaussian(&y, sigma));
    let hi = grid.extrema(&y, 1, f32::max);
    page.as_flat_samples_mut()
        .samples
        .par_chunks_exact_mut(4)
        .enumerate()
        .for_each(|(i, pixel)| {
            if blur[i] <= 0.0 || guard[i] <= 0.01 {
                return;
            }
            let target = 0.6 + 0.8 * blur[i];
            let weights = [0.6, 0.9, 1.3].map(|sigma| (-(target - sigma).powi(2) / 0.08).exp());
            let detail = details
                .iter()
                .zip(weights)
                .map(|(layer, weight)| (y[i] - layer[i]) * weight)
                .sum::<f32>()
                / (weights.iter().sum::<f32>() + 1e-6);
            let amount = unit(blur[i] / 0.7);
            let halo = 4.0 + 30.0 * amount;
            let adjusted = (y[i] + 5.0 * amount.powf(1.2) * guard[i] * detail)
                .clamp(lo[i] - halo, hi[i] + halo);
            let delta = adjusted - y[i];
            if delta.abs() >= 0.5 {
                for c in 0..3 {
                    pixel[c] = (f32::from(pixel[c]) + delta).round().clamp(0.0, 255.0) as u8;
                }
            }
        });
}

fn halftone_guard(grid: &Grid, y: &[f32], ink: &[f32]) -> Vec<f32> {
    let mut fine = grid.gaussian(y, 0.8);
    fine.par_iter_mut()
        .zip(y)
        .for_each(|(smooth, &p)| *smooth = (p - *smooth).abs());
    let smooth = grid.gaussian(y, 0.7);
    let mut tensor = [vec![0.0; y.len()], vec![0.0; y.len()], vec![0.0; y.len()]];
    let [xx, yy, xy] = &mut tensor;
    xx.par_chunks_exact_mut(grid.w)
        .zip(yy.par_chunks_exact_mut(grid.w))
        .zip(xy.par_chunks_exact_mut(grid.w))
        .enumerate()
        .for_each(|(iy, ((xx, yy), xy))| {
            let (top, bottom) = (iy.saturating_sub(1), (iy + 1).min(grid.h - 1));
            let top = &smooth[top * grid.w..(top + 1) * grid.w];
            let middle = &smooth[iy * grid.w..(iy + 1) * grid.w];
            let bottom = &smooth[bottom * grid.w..(bottom + 1) * grid.w];
            for ix in 0..grid.w {
                let (left, right) = (ix.saturating_sub(1), (ix + 1).min(grid.w - 1));
                let gx = top[right] + 2.0 * middle[right] + bottom[right]
                    - top[left]
                    - 2.0 * middle[left]
                    - bottom[left];
                let gy = bottom[left] + 2.0 * bottom[ix] + bottom[right]
                    - top[left]
                    - 2.0 * top[ix]
                    - top[right];
                xx[ix] = gx * gx;
                yy[ix] = gy * gy;
                xy[ix] = gx * gy;
            }
        });
    let [xx, yy, xy] = tensor;
    let guard = grid.control_map([xx, yy, xy, fine], 2.5, |i, [xx, yy, xy, busy]| {
        let coherence = ((xx - yy).powi(2) + 4.0 * xy.powi(2)).sqrt() / (xx + yy + 1e-3);
        let strokes = unit((coherence - 0.25) / 0.35);
        unit((90.0 - ink[i]) / 50.0).max(strokes * (1.0 - 0.7 * unit((busy - 6.0) / 10.0)))
    });
    grid.gaussian(&guard, 1.0)
}

fn blur_excess(grid: &Grid, y: &[f32]) -> Vec<f32> {
    let mut gradient = vec![0.0; y.len()];
    gradient
        .par_chunks_exact_mut(grid.w)
        .enumerate()
        .for_each(|(iy, row)| {
            let (top, bottom) = (iy.saturating_sub(1), (iy + 1).min(grid.h - 1));
            let top_row = &y[top * grid.w..(top + 1) * grid.w];
            let middle = &y[iy * grid.w..(iy + 1) * grid.w];
            let bottom_row = &y[bottom * grid.w..(bottom + 1) * grid.w];
            for (ix, output) in row.iter_mut().enumerate() {
                let (left, right) = (ix.saturating_sub(1), (ix + 1).min(grid.w - 1));
                let gx = (middle[right] - middle[left]) / (right - left) as f32;
                let gy = (bottom_row[ix] - top_row[ix]) / (bottom - top) as f32;
                *output = gx.hypot(gy);
            }
        });
    let min = grid.extrema(y, 3, f32::min);
    let max = grid.extrema(y, 3, f32::max);
    let peak = grid.extrema(&gradient, 1, f32::max);
    let mut fields = [
        Vec::with_capacity(y.len()),
        Vec::with_capacity(y.len()),
        Vec::with_capacity(y.len()),
    ];
    for i in 0..y.len() {
        let contrast = max[i] - min[i];
        let present = if gradient[i] == peak[i] && contrast > 120.0 {
            1.0
        } else {
            0.0
        };
        let weight = present * gradient[i];
        let edge_width = (contrast / gradient[i].max(1.0)).clamp(2.0, 4.0);
        for (layer, v) in fields
            .iter_mut()
            .zip([edge_width * weight, weight, present])
        {
            layer.push(v);
        }
    }
    grid.control_map(fields, 4.0, |_, [width, weight, density]| {
        (width / weight.max(1e-3) - 2.0).clamp(0.0, 1.5) * unit(density / 0.01)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptive_sharpen_operates_on_display_pixels() {
        let source = RgbaImage::from_fn(480, 800, |x, _| {
            let shade = ((x % 120).saturating_sub(55) * 12).min(255) as u8;
            image::Rgba([shade, shade, shade, 255])
        });
        let options = ComicOptions {
            sharpen: true,
            ..Default::default()
        };
        let size = Some([240, 400]);
        let preview = options.render(&source, None);
        assert_eq!(preview, source);

        let mut expected = ComicOptions::default().render(&source, size);
        let resized = expected.clone();
        adaptive_sharpen(&mut expected);
        assert_ne!(expected, resized);
        assert_eq!(options.render(&source, size), expected);
    }
}
