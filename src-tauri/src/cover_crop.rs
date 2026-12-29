use crate::models::{CoverCropMeta, CropRect};
use image::imageops::FilterType;
use image::{DynamicImage, GenericImageView, RgbImage};
use std::path::Path;

pub const DISPLAY_MAX_DIM: u32 = 960;
pub const RAW_BACKUP_MAX_DIM: u32 = 1600;

pub fn target_ratio_for_media(media_type: &str) -> f32 {
    match media_type {
        "game" => 16.0 / 9.0,
        "video" | "novel" => 2.0 / 3.0,
        "comic" => 3.0 / 4.0,
        _ => 4.0 / 3.0,
    }
}

/// 三层封面处理中的自动分析层（第 1 层保真 + 第 2 层保守自动裁剪）：
/// - 对正常比例（0.55 ~ 2.05）且无明显纯白/纯黑边或长图分隔带的封面，直接原样保留返回 None。
/// - 仅在检测到明显白/黑外边框、竖版介绍长图横向分隔带、或极端超宽/超高比例时才执行保守裁剪。
pub fn analyze_and_auto_crop(
    img: &DynamicImage,
    target_ratio: f32,
) -> (DynamicImage, Option<CoverCropMeta>) {
    let (orig_w, orig_h) = img.dimensions();
    if orig_w < 32 || orig_h < 32 {
        return (img.clone(), None);
    }

    // 缩放到 <= 320px 做快速像素分析（毫秒级）
    let scale = (320.0 / (orig_w.max(orig_h) as f32)).min(1.0);
    let small_w = ((orig_w as f32) * scale).round().max(16.0) as u32;
    let small_h = ((orig_h as f32) * scale).round().max(16.0) as u32;
    let rgb = img.resize_exact(small_w, small_h, FilterType::Triangle).to_rgb8();

    let mut x0: u32 = 0;
    let mut y0: u32 = 0;
    let mut x1: u32 = small_w;
    let mut y1: u32 = small_h;
    let mut changed = false;

    // Step 1: 切除纯白 / 纯黑外边框
    if let Some((nx0, ny0, nx1, ny1)) = trim_solid_borders(&rgb, x0, y0, x1, y1) {
        let removed_w = (x1 - x0) - (nx1 - nx0);
        let removed_h = (y1 - y0) - (ny1 - ny0);
        if (removed_w as f32) >= (small_w as f32) * 0.04
            || (removed_h as f32) >= (small_h as f32) * 0.04
        {
            x0 = nx0;
            y0 = ny0;
            x1 = nx1;
            y1 = ny1;
            changed = true;
        }
    }

    // Step 2: 竖图检测横向纯色/白条分隔带（长图介绍 / 顶图 + 九宫格）
    let cur_w = x1 - x0;
    let cur_h = y1 - y0;
    if (cur_h as f32) > (cur_w as f32) * 1.15 {
        if let Some(split_y) = find_vertical_promo_split(&rgb, x0, y0, x1, y1) {
            y1 = split_y;
            if let Some((nx0, ny0, nx1, ny1)) = trim_solid_borders(&rgb, x0, y0, x1, y1) {
                x0 = nx0;
                y0 = ny0;
                x1 = nx1;
                y1 = ny1;
            }
            changed = true;
        }
    }

    // Step 3: 极端超宽 (> 2.05) 或极端超高 (< 0.55) 比例时，按细节密度 + 偏上权重框出主体区
    let cur_w = x1 - x0;
    let cur_h = y1 - y0;
    let cur_ratio = (cur_w as f32) / (cur_h.max(1) as f32);
    if cur_ratio > 2.05 {
        // 超宽条幅（如 960x288, 3.33:1）：取全高、宽约为高度 1.65 倍（或贴近目标比例）的最高信息量窗口
        let desired_ratio = target_ratio.clamp(1.33, 1.78);
        let win_w = ((cur_h as f32) * desired_ratio).round() as u32;
        if win_w > 0 && win_w < cur_w {
            let best_x = best_horizontal_window(&rgb, x0, y0, x1, y1, win_w);
            x0 = best_x;
            x1 = (best_x + win_w).min(small_w);
            changed = true;
        }
    } else if cur_ratio < 0.55 {
        // 超高竖条且未检测到明显白条分隔：取全宽、高约为宽度 1/0.75 的偏上高信息量窗口
        let desired_ratio = target_ratio.clamp(0.70, 1.0);
        let win_h = ((cur_w as f32) / desired_ratio).round() as u32;
        if win_h > 0 && win_h < cur_h {
            let best_y = best_vertical_window(&rgb, x0, y0, x1, y1, win_h);
            y0 = best_y;
            y1 = (best_y + win_h).min(small_h);
            changed = true;
        }
    }

    if !changed {
        return (img.clone(), None);
    }

    let rect = CropRect {
        x: (x0 as f32 / small_w as f32).clamp(0.0, 0.95),
        y: (y0 as f32 / small_h as f32).clamp(0.0, 0.95),
        w: ((x1 - x0) as f32 / small_w as f32).clamp(0.05, 1.0),
        h: ((y1 - y0) as f32 / small_h as f32).clamp(0.05, 1.0),
    };
    let cropped = crop_dynamic_image(img, &rect);
    let meta = CoverCropMeta {
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
        mode: "auto".to_string(),
    };
    (cropped, Some(meta))
}

pub fn crop_dynamic_image(img: &DynamicImage, rect: &CropRect) -> DynamicImage {
    let (w, h) = img.dimensions();
    let rx = (rect.x.clamp(0.0, 0.99) * w as f32).round() as u32;
    let ry = (rect.y.clamp(0.0, 0.99) * h as f32).round() as u32;
    let rw = ((rect.w.clamp(0.02, 1.0) * w as f32).round() as u32)
        .max(1)
        .min(w.saturating_sub(rx).max(1));
    let rh = ((rect.h.clamp(0.02, 1.0) * h as f32).round() as u32)
        .max(1)
        .min(h.saturating_sub(ry).max(1));
    img.crop_imm(rx, ry, rw, rh)
}

pub fn save_dynamic_webp(img: &DynamicImage, max_dim: u32, out_path: &Path) -> Result<(), String> {
    if let Some(parent) = out_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("创建封面目录失败 {}: {e}", parent.display()))?;
    }
    let (w, h) = img.dimensions();
    let resized = if w > max_dim || h > max_dim {
        img.resize(max_dim, max_dim, FilterType::Triangle)
    } else {
        img.clone()
    };
    resized
        .save_with_format(out_path, image::ImageFormat::WebP)
        .map_err(|e| format!("保存 WebP 封面失败: {e}"))
}

fn is_near_white(r: u8, g: u8, b: u8) -> bool {
    r >= 240 && g >= 240 && b >= 240
}

fn is_near_black(r: u8, g: u8, b: u8) -> bool {
    r <= 16 && g <= 16 && b <= 16
}

fn row_is_solid_bw(rgb: &RgbImage, y: u32, x0: u32, x1: u32) -> bool {
    let len = x1.saturating_sub(x0);
    if len == 0 {
        return false;
    }
    let mut white = 0u32;
    let mut black = 0u32;
    for x in x0..x1 {
        let p = rgb.get_pixel(x, y).0;
        if is_near_white(p[0], p[1], p[2]) {
            white += 1;
        } else if is_near_black(p[0], p[1], p[2]) {
            black += 1;
        }
    }
    let threshold = ((len as f32) * 0.90) as u32;
    white >= threshold || black >= threshold
}

fn col_is_solid_bw(rgb: &RgbImage, x: u32, y0: u32, y1: u32) -> bool {
    let len = y1.saturating_sub(y0);
    if len == 0 {
        return false;
    }
    let mut white = 0u32;
    let mut black = 0u32;
    for y in y0..y1 {
        let p = rgb.get_pixel(x, y).0;
        if is_near_white(p[0], p[1], p[2]) {
            white += 1;
        } else if is_near_black(p[0], p[1], p[2]) {
            black += 1;
        }
    }
    let threshold = ((len as f32) * 0.90) as u32;
    white >= threshold || black >= threshold
}

fn trim_solid_borders(
    rgb: &RgbImage,
    mut x0: u32,
    mut y0: u32,
    mut x1: u32,
    mut y1: u32,
) -> Option<(u32, u32, u32, u32)> {
    let orig_w = x1 - x0;
    let orig_h = y1 - y0;
    while y0 + 1 < y1 && row_is_solid_bw(rgb, y0, x0, x1) {
        y0 += 1;
    }
    while y1 > y0 + 1 && row_is_solid_bw(rgb, y1 - 1, x0, x1) {
        y1 -= 1;
    }
    while x0 + 1 < x1 && col_is_solid_bw(rgb, x0, y0, y1) {
        x0 += 1;
    }
    while x1 > x0 + 1 && col_is_solid_bw(rgb, x1 - 1, y0, y1) {
        x1 -= 1;
    }
    let new_w = x1 - x0;
    let new_h = y1 - y0;
    if (new_w as f32) < (orig_w as f32) * 0.30 || (new_h as f32) < (orig_h as f32) * 0.25 {
        return None;
    }
    Some((x0, y0, x1, y1))
}

fn row_is_uniform_divider(rgb: &RgbImage, y: u32, x0: u32, x1: u32) -> bool {
    if row_is_solid_bw(rgb, y, x0, x1) {
        return true;
    }
    let len = x1.saturating_sub(x0);
    if len < 8 {
        return false;
    }
    let mut diff_sum: u32 = 0;
    let mut prev = rgb.get_pixel(x0, y).0;
    for x in (x0 + 1)..x1 {
        let cur = rgb.get_pixel(x, y).0;
        diff_sum += (cur[0].abs_diff(prev[0]) as u32)
            + (cur[1].abs_diff(prev[1]) as u32)
            + (cur[2].abs_diff(prev[2]) as u32);
        prev = cur;
    }
    let avg_diff = (diff_sum as f32) / ((len - 1) as f32 * 3.0);
    avg_diff < 2.2
}

/// 扫描竖版长图中的横向分隔带，若顶部主视觉块高度合理（0.42w ~ 1.35w），返回分隔带起始 y。
fn find_vertical_promo_split(rgb: &RgbImage, x0: u32, y0: u32, x1: u32, y1: u32) -> Option<u32> {
    let w = (x1 - x0) as f32;
    let h = y1 - y0;
    let min_top = (w * 0.42).round() as u32;
    let max_top = ((w * 1.35).round() as u32).min(((h as f32) * 0.80) as u32);
    if min_top >= max_top {
        return None;
    }
    let min_band = ((h as f32) * 0.012).round().max(3.0) as u32;

    let mut run_start: Option<u32> = None;
    for rel_y in min_top..max_top {
        let y = y0 + rel_y;
        if row_is_uniform_divider(rgb, y, x0, x1) {
            if run_start.is_none() {
                run_start = Some(y);
            }
            if let Some(st) = run_start {
                if y - st + 1 >= min_band {
                    return Some(st);
                }
            }
        } else {
            run_start = None;
        }
    }
    None
}

fn pixel_energy(rgb: &RgbImage, x: u32, y: u32, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
    let p = rgb.get_pixel(x, y).0;
    let luma = |c: [u8; 3]| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32;
    let c0 = luma(p);
    let dx = if x + 1 < x1 {
        (luma(rgb.get_pixel(x + 1, y).0) - c0).abs()
    } else if x > x0 {
        (luma(rgb.get_pixel(x - 1, y).0) - c0).abs()
    } else {
        0.0
    };
    let dy = if y + 1 < y1 {
        (luma(rgb.get_pixel(x, y + 1).0) - c0).abs()
    } else if y > y0 {
        (luma(rgb.get_pixel(x, y - 1).0) - c0).abs()
    } else {
        0.0
    };
    let max_c = p[0].max(p[1]).max(p[2]) as f32;
    let min_c = p[0].min(p[1]).min(p[2]) as f32;
    let sat = max_c - min_c;
    (dx + dy) + 0.25 * sat
}

fn best_horizontal_window(
    rgb: &RgbImage,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    win_w: u32,
) -> u32 {
    let w = (x1 - x0) as usize;
    let mut col_scores = vec![0.0f32; w];
    for ix in 0..w {
        let x = x0 + ix as u32;
        let mut s = 0.0f32;
        for y in y0..y1 {
            let y_norm = (y - y0) as f32 / (y1 - y0).max(1) as f32;
            let upper_weight = 1.0 + 0.15 * (1.0 - y_norm);
            s += pixel_energy(rgb, x, y, x0, y0, x1, y1) * upper_weight;
        }
        col_scores[ix] = s;
    }

    let ww = (win_w as usize).min(w);
    let mut window_sum: f32 = col_scores[..ww].iter().sum();
    let mut best_score = window_sum;
    let mut best_ix = 0usize;
    for ix in 1..=(w - ww) {
        window_sum += col_scores[ix + ww - 1] - col_scores[ix - 1];
        // 极轻微中心偏好，避免纯平区域漂到最边角
        let center_dist = ((ix as f32 + ww as f32 * 0.5) / (w as f32) - 0.5).abs();
        let score = window_sum * (1.0 - 0.04 * center_dist);
        if score > best_score {
            best_score = score;
            best_ix = ix;
        }
    }
    x0 + best_ix as u32
}

fn best_vertical_window(
    rgb: &RgbImage,
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    win_h: u32,
) -> u32 {
    let h = (y1 - y0) as usize;
    let mut row_scores = vec![0.0f32; h];
    for iy in 0..h {
        let y = y0 + iy as u32;
        let y_norm = iy as f32 / h.max(1) as f32;
        // 竖版长图明显偏好顶部主画面
        let upper_weight = 1.25 - 0.35 * y_norm;
        let mut s = 0.0f32;
        for x in x0..x1 {
            s += pixel_energy(rgb, x, y, x0, y0, x1, y1);
        }
        row_scores[iy] = s * upper_weight;
    }

    let wh = (win_h as usize).min(h);
    let mut window_sum: f32 = row_scores[..wh].iter().sum();
    let mut best_score = window_sum;
    let mut best_iy = 0usize;
    for iy in 1..=(h - wh) {
        window_sum += row_scores[iy + wh - 1] - row_scores[iy - 1];
        if window_sum > best_score {
            best_score = window_sum;
            best_iy = iy;
        }
    }
    y0 + best_iy as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    fn paint_pattern(img: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32) {
        for y in y0..y1 {
            for x in x0..x1 {
                let r = ((x * 7 + y * 3) % 200 + 25) as u8;
                let g = ((x * 5 + y * 11) % 180 + 30) as u8;
                let b = ((x * 13 + y * 2) % 190 + 35) as u8;
                img.put_pixel(x, y, Rgb([r, g, b]));
            }
        }
    }

    #[test]
    fn test_normal_16_9_and_4_3_stay_untouched() {
        let mut wide = RgbImage::new(320, 180);
        paint_pattern(&mut wide, 0, 0, 320, 180);
        let (_, meta_w) = analyze_and_auto_crop(&DynamicImage::ImageRgb8(wide), 4.0 / 3.0);
        assert!(meta_w.is_none(), "normal 16:9 cover should not be cropped");

        let mut portrait = RgbImage::new(240, 320);
        paint_pattern(&mut portrait, 0, 0, 240, 320);
        let (_, meta_p) = analyze_and_auto_crop(&DynamicImage::ImageRgb8(portrait), 4.0 / 3.0);
        assert!(meta_p.is_none(), "normal 3:4 cover should not be cropped");
    }

    #[test]
    fn test_trims_white_ad_borders() {
        let mut img = RgbImage::from_pixel(300, 300, Rgb([255, 255, 255]));
        paint_pattern(&mut img, 0, 0, 300, 210);
        let (cropped, meta) = analyze_and_auto_crop(&DynamicImage::ImageRgb8(img), 4.0 / 3.0);
        assert!(meta.is_some());
        let (cw, ch) = cropped.dimensions();
        assert_eq!(cw, 300);
        assert!(ch <= 216 && ch >= 204, "expected ~210 height, got {ch}");
    }

    #[test]
    fn test_splits_vertical_promo_long_image_to_top_block() {
        // 模拟长图：顶部 240x180 主图 + 20px 白色分隔带 + 底部 240x300 介绍截图区
        let mut img = RgbImage::from_pixel(240, 500, Rgb([255, 255, 255]));
        paint_pattern(&mut img, 0, 0, 240, 180);
        paint_pattern(&mut img, 0, 200, 240, 500);
        let (cropped, meta) = analyze_and_auto_crop(&DynamicImage::ImageRgb8(img), 4.0 / 3.0);
        assert!(meta.is_some());
        let (cw, ch) = cropped.dimensions();
        assert_eq!(cw, 240);
        assert!(ch <= 188 && ch >= 172, "expected ~180 top block, got {ch}");
    }

    #[test]
    fn test_extreme_ultrawide_banner_crops_subject() {
        // 模拟 960x288 (3.33:1) 超宽横幅，主体集中在右侧
        let mut img = RgbImage::from_pixel(480, 144, Rgb([40, 45, 55]));
        paint_pattern(&mut img, 270, 10, 460, 134);
        let (cropped, meta) = analyze_and_auto_crop(&DynamicImage::ImageRgb8(img), 4.0 / 3.0);
        let m = meta.expect("ultrawide banner should be cropped");
        assert!(m.x > 0.35, "crop window should shift toward right subject, got x={}", m.x);
        assert!(cropped.width() < 300);
    }
}
