
use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::{Dav1dContext, Dav1dSettings};
use rav1d::include::dav1d::headers::*;
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::*;
use std::mem::MaybeUninit;
use std::ptr::NonNull;

struct Planes {
    w: usize,
    h: usize,
    bpc: u32,
    layout: u32,
    full_range: bool,
    matrix: u32,
    y: Vec<u16>,
    u: Vec<u16>,
    v: Vec<u16>,
    cw: usize,
}

fn decode_av1(obu: &[u8]) -> Result<Planes, String> {
    unsafe {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        dav1d_default_settings(NonNull::new(settings.as_mut_ptr()).unwrap());
        let mut settings = settings.assume_init();
        settings.n_threads = std::thread::available_parallelism().map(|n| n.get().min(8) as i32).unwrap_or(2);
        settings.max_frame_delay = 1;

        let mut ctx: Option<Dav1dContext> = None;
        let r = dav1d_open(NonNull::new(&mut ctx), NonNull::new(&mut settings));
        if r.0 != 0 || ctx.is_none() {
            return Err(format!("AV1 decoder could not start ({})", r.0));
        }

        let mut data = Dav1dData::default();
        let buf = dav1d_data_create(NonNull::new(&mut data), obu.len());
        if buf.is_null() {
            dav1d_close(NonNull::new(&mut ctx));
            return Err("out of memory".into());
        }
        std::ptr::copy_nonoverlapping(obu.as_ptr(), buf, obu.len());

        let mut pic = Dav1dPicture::default();
        let mut got = false;
        for _ in 0..1000 {
            if data.sz > 0 {
                let r = dav1d_send_data(ctx, NonNull::new(&mut data));
                if r.0 != 0 && !is_again(r.0) {
                    dav1d_data_unref(NonNull::new(&mut data));
                    dav1d_close(NonNull::new(&mut ctx));
                    return Err(format!("AV1 data was refused ({})", r.0));
                }
            }
            let r = dav1d_get_picture(ctx, NonNull::new(&mut pic));
            if r.0 == 0 {
                got = true;
                break;
            }
            if !is_again(r.0) {
                break;
            }
            if data.sz == 0 {
                let r = dav1d_get_picture(ctx, NonNull::new(&mut pic));
                got = r.0 == 0;
                break;
            }
        }
        if data.sz > 0 {
            dav1d_data_unref(NonNull::new(&mut data));
        }
        if !got {
            dav1d_close(NonNull::new(&mut ctx));
            return Err("the AV1 stream held no picture".into());
        }

        let w = pic.p.w as usize;
        let h = pic.p.h as usize;
        let bpc = pic.p.bpc as u32;
        let layout = pic.p.layout;
        let (mut full_range, mut matrix) = (false, DAV1D_MC_BT601);
        if let Some(seq) = pic.seq_hdr {
            let seq = seq.as_ref();
            full_range = seq.color_range != 0;
            matrix = seq.mtrx;
        }
        let (cw, ch) = match layout {
            DAV1D_PIXEL_LAYOUT_I420 => ((w + 1) / 2, (h + 1) / 2),
            DAV1D_PIXEL_LAYOUT_I422 => ((w + 1) / 2, h),
            DAV1D_PIXEL_LAYOUT_I444 => (w, h),
            _ => (0, 0),
        };
        let read_plane = |idx: usize, pw: usize, ph: usize, stride: isize| -> Vec<u16> {
            let mut out = vec![0u16; pw * ph];
            let Some(base) = pic.data[idx] else { return out };
            let base = base.as_ptr() as *const u8;
            for row in 0..ph {
                let line = base.offset(row as isize * stride);
                for col in 0..pw {
                    out[row * pw + col] = if bpc == 8 {
                        *line.add(col) as u16
                    } else {
                        *(line as *const u16).add(col)
                    };
                }
            }
            out
        };
        let y = read_plane(0, w, h, pic.stride[0]);
        let (u, v) = if cw > 0 {
            (read_plane(1, cw, ch, pic.stride[1]), read_plane(2, cw, ch, pic.stride[1]))
        } else {
            (Vec::new(), Vec::new())
        };
        dav1d_picture_unref(NonNull::new(&mut pic));
        dav1d_close(NonNull::new(&mut ctx));
        Ok(Planes { w, h, bpc, layout, full_range, matrix, y, u, v, cw })
    }
}

fn is_again(code: i32) -> bool {
    code == -11
}

pub fn decode(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    let data = avif_parse::read_avif(&mut std::io::Cursor::new(bytes)).map_err(|e| format!("AVIF: {e}"))?;
    let color = decode_av1(&data.primary_item)?;
    let alpha = match &data.alpha_item {
        Some(a) => decode_av1(a).ok(),
        None => None,
    };

    let max = ((1u32 << color.bpc) - 1) as f32;
    let (kr, kb) = match color.matrix {
        DAV1D_MC_BT709 => (0.2126, 0.0722),
        DAV1D_MC_FCC => (0.30, 0.11),
        DAV1D_MC_SMPTE240 => (0.212, 0.087),
        DAV1D_MC_BT2020_NCL => (0.2627, 0.0593),
        _ => (0.299, 0.114),
    };
    let kg = 1.0 - kr - kb;
    let identity = color.matrix == DAV1D_MC_IDENTITY;
    let mono = color.layout == DAV1D_PIXEL_LAYOUT_I400;
    let (sx, sy) = match color.layout {
        DAV1D_PIXEL_LAYOUT_I420 => (1, 1),
        DAV1D_PIXEL_LAYOUT_I422 => (1, 0),
        _ => (0, 0),
    };
    let scale = max / 255.0;
    let mut out = image::RgbaImage::new(color.w as u32, color.h as u32);
    for y in 0..color.h {
        for x in 0..color.w {
            let yy = color.y[y * color.w + x] as f32;
            let (cb, cr) = if mono {
                (max / 2.0 + 0.5, max / 2.0 + 0.5)
            } else {
                let ci = (y >> sy) * color.cw + (x >> sx);
                (color.u[ci] as f32, color.v[ci] as f32)
            };
            let (r, g, b) = if identity {
                (cr, yy, cb)
            } else {
                let (yn, pb, pr) = if color.full_range {
                    (yy / max, (cb - (max + 1.0) / 2.0) / max, (cr - (max + 1.0) / 2.0) / max)
                } else {
                    let s = max / 255.0;
                    ((yy - 16.0 * s) / (219.0 * s), (cb - 128.0 * s) / (224.0 * s), (cr - 128.0 * s) / (224.0 * s))
                };
                let r = yn + 2.0 * (1.0 - kr) * pr;
                let b = yn + 2.0 * (1.0 - kb) * pb;
                let g = (yn - kr * r - kb * b) / kg;
                (r * max, g * max, b * max)
            };
            let a = match &alpha {
                Some(al) if al.w == color.w && al.h == color.h => {
                    let av = al.y[y * al.w + x] as f32;
                    let amax = ((1u32 << al.bpc) - 1) as f32;
                    if al.full_range {
                        av / amax * 255.0
                    } else {
                        let s = amax / 255.0;
                        ((av - 16.0 * s) / (219.0 * s)) * 255.0
                    }
                }
                _ => 255.0,
            };
            let px = |v: f32| (v / scale).round().clamp(0.0, 255.0) as u8;
            let mut rgba = [px(r), px(g), px(b), a.round().clamp(0.0, 255.0) as u8];
            if data.premultiplied_alpha && rgba[3] > 0 && rgba[3] < 255 {
                for c in 0..3 {
                    rgba[c] = ((rgba[c] as u32 * 255) / rgba[3] as u32).min(255) as u8;
                }
            }
            out.put_pixel(x as u32, y as u32, image::Rgba(rgba));
        }
    }
    Ok(out)
}
