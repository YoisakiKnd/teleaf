//! Triangle resampling with one floating-point row, rather than a full canvas.
//! Borrowed image views also avoid copying a zoom crop before resizing it.
use image::{DynamicImage, GenericImageView, Pixel, Rgba, RgbaImage};

pub fn fit(width: u32, height: u32, max_width: u32, max_height: u32) -> (u32, u32) {
    let ratio = (f64::from(max_width) / f64::from(width.max(1)))
        .min(f64::from(max_height) / f64::from(height.max(1)));
    (
        (f64::from(width) * ratio).round().max(1.0) as u32,
        (f64::from(height) * ratio).round().max(1.0) as u32,
    )
}

struct Sample {
    first: u32,
    weights: Vec<f32>,
}

fn sample(source: u32, target: u32, position: u32) -> Sample {
    let ratio = source as f32 / target as f32;
    let support = ratio.max(1.0);
    let center = (position as f32 + 0.5) * ratio;
    let first = ((center - support).floor() as i64).clamp(0, i64::from(source) - 1) as u32;
    let end =
        ((center + support).ceil() as i64).clamp(i64::from(first) + 1, i64::from(source)) as u32;
    let mut weights: Vec<_> = (first..end)
        .map(|index| (1.0 - ((index as f32 - (center - 0.5)) / support).abs()).max(0.0))
        .collect();
    let total: f32 = weights.iter().sum();
    for weight in &mut weights {
        *weight /= total;
    }
    Sample { first, weights }
}

#[cfg(test)]
pub fn resize<I: GenericImageView>(source: &I, width: u32, height: u32) -> RgbaImage
where
    I::Pixel: Pixel<Subpixel = u8>,
{
    resize_into(source, width, height, width, height)
}

pub fn crop_resize(
    source: &DynamicImage,
    region: (u32, u32, u32, u32),
    width: u32,
    height: u32,
) -> RgbaImage {
    crop_into(source, region, (width, height), (width, height))
}

pub fn crop_canvas(
    source: &DynamicImage,
    region: (u32, u32, u32, u32),
    width: u32,
    height: u32,
) -> RgbaImage {
    crop_into(
        source,
        region,
        fit(region.2, region.3, width, height),
        (width, height),
    )
}

/// Composite before filtering so the hidden colors of transparent source pixels
/// do not leave a fringe along opaque edges.
pub fn jpeg_pixels(source: &DynamicImage, width: u32, height: u32) -> image::RgbImage {
    struct OnWhite<'a, I>(&'a I);
    impl<I> GenericImageView for OnWhite<'_, I>
    where
        I: GenericImageView,
        I::Pixel: Pixel<Subpixel = u8>,
    {
        type Pixel = image::Rgb<u8>;

        fn dimensions(&self) -> (u32, u32) {
            self.0.dimensions()
        }

        fn get_pixel(&self, x: u32, y: u32) -> Self::Pixel {
            let [r, g, b, a] = self.0.get_pixel(x, y).to_rgba().0;
            let alpha = u16::from(a);
            let blend = |channel: u8| {
                ((u16::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
            };
            image::Rgb([blend(r), blend(g), blend(b)])
        }
    }

    fn sample_white<I>(source: &I, width: u32, height: u32) -> image::RgbImage
    where
        I: GenericImageView,
        I::Pixel: Pixel<Subpixel = u8>,
    {
        let source = OnWhite(source);
        if source.dimensions() == (width, height) {
            image::RgbImage::from_fn(width, height, |x, y| source.get_pixel(x, y))
        } else {
            image::imageops::resize(
                &source,
                width,
                height,
                image::imageops::FilterType::CatmullRom,
            )
        }
    }

    match source {
        DynamicImage::ImageRgb8(image) => {
            if image.dimensions() == (width, height) {
                image.clone()
            } else {
                image::imageops::resize(
                    image,
                    width,
                    height,
                    image::imageops::FilterType::CatmullRom,
                )
            }
        }
        DynamicImage::ImageRgba8(image) => sample_white(image, width, height),
        DynamicImage::ImageLuma8(image) => sample_white(image, width, height),
        DynamicImage::ImageLumaA8(image) => sample_white(image, width, height),
        _ => sample_white(source, width, height),
    }
}

fn crop_into(
    source: &DynamicImage,
    region: (u32, u32, u32, u32),
    (width, height): (u32, u32),
    (canvas_width, canvas_height): (u32, u32),
) -> RgbaImage {
    let (x, y, w, h) = region;
    // Dispatch once for common formats instead of matching DynamicImage on
    // every source pixel. RGB inputs need no whole-image RGBA conversion.
    macro_rules! from_buffer {
        ($buffer:expr) => {
            resize_into(
                &*$buffer.view(x, y, w, h),
                width,
                height,
                canvas_width,
                canvas_height,
            )
        };
    }
    match source {
        DynamicImage::ImageRgb8(buffer) => from_buffer!(buffer),
        DynamicImage::ImageRgba8(buffer) => from_buffer!(buffer),
        DynamicImage::ImageLuma8(buffer) => from_buffer!(buffer),
        DynamicImage::ImageLumaA8(buffer) => from_buffer!(buffer),
        _ => from_buffer!(source),
    }
}

/// Preserve aspect ratio, padding the bottom/right of a terminal cell canvas.
#[cfg(test)]
pub fn canvas(
    source: &impl GenericImageView<Pixel = Rgba<u8>>,
    width: u32,
    height: u32,
) -> RgbaImage {
    let (inner_width, inner_height) = fit(source.width(), source.height(), width, height);
    resize_into(source, inner_width, inner_height, width, height)
}

fn resize_into<I: GenericImageView>(
    source: &I,
    width: u32,
    height: u32,
    canvas_width: u32,
    canvas_height: u32,
) -> RgbaImage
where
    I::Pixel: Pixel<Subpixel = u8>,
{
    let mut output = RgbaImage::new(canvas_width, canvas_height);
    if source.width() == 0 || source.height() == 0 || width == 0 || height == 0 {
        return output;
    }
    if (width, height) == source.dimensions() {
        for y in 0..height {
            for x in 0..width {
                output.put_pixel(x, y, source.get_pixel(x, y).to_rgba());
            }
        }
        return output;
    }
    filter_rows(
        source.dimensions(),
        (width, height),
        &mut output,
        |y, weight, row| {
            for (x, pixel) in row.iter_mut().enumerate() {
                accumulate(pixel, source.get_pixel(x as u32, y).to_rgba().0, weight);
            }
            Ok::<_, std::convert::Infallible>(())
        },
    )
    .unwrap();
    output
}

#[inline]
fn accumulate(pixel: &mut [f32; 4], input: [u8; 4], weight: f32) {
    let alpha = f32::from(input[3]) / 255.0;
    pixel[3] += alpha * weight;
    for channel in 0..3 {
        pixel[channel] += f32::from(input[channel]) * alpha * weight;
    }
}

// A forward-only decoder can reuse the same filter as an in-memory crop.
// Keep just the overlapping source rows within one vertical triangle.
pub(crate) fn scanlines(
    (w, h): (u32, u32),
    (width, height): (u32, u32),
    channels: usize,
    mut read: impl FnMut(&mut [u8]) -> Result<(), String>,
) -> Result<RgbaImage, String> {
    debug_assert!(matches!(channels, 3 | 4) && width <= w && height <= h);
    let mut output = RgbaImage::new(width, height);
    let stride = w as usize * channels;
    if (w, h) == (width, height) {
        // Identity crops must also preserve RGB behind a fully transparent pixel.
        let mut source = vec![0; stride];
        for row in output.rows_mut() {
            read(&mut source)?;
            for (dst, src) in row.zip(source.chunks_exact(channels)) {
                *dst = Rgba([src[0], src[1], src[2], src.get(3).copied().unwrap_or(255)]);
            }
        }
        return Ok(output);
    }
    let count = (2 * h.div_ceil(height) + 2).min(h);
    let mut rows = vec![0; stride * count as usize];
    let mut next = 0;
    filter_rows((w, h), (width, height), &mut output, |y, weight, row| {
        while next <= y {
            let start = (next % count) as usize * stride;
            read(&mut rows[start..start + stride])?;
            next += 1;
        }
        debug_assert!(next - y <= count);
        let start = (y % count) as usize * stride;
        for (dst, src) in row
            .iter_mut()
            .zip(rows[start..start + stride].chunks_exact(channels))
        {
            accumulate(
                dst,
                [src[0], src[1], src[2], src.get(3).copied().unwrap_or(255)],
                weight,
            );
        }
        Ok::<_, String>(())
    })?;
    Ok(output)
}

fn filter_rows<E>(
    (w, h): (u32, u32),
    (width, height): (u32, u32),
    output: &mut RgbaImage,
    mut add_row: impl FnMut(u32, f32, &mut [[f32; 4]]) -> Result<(), E>,
) -> Result<(), E> {
    let horizontal: Vec<_> = (0..width).map(|x| sample(w, width, x)).collect();
    let mut row = vec![[0.0f32; 4]; w as usize];
    for y in 0..height {
        let vertical = sample(h, height, y);
        row.fill([0.0; 4]);
        // Traverse each source row consecutively to keep reads cache friendly.
        for (offset, weight) in vertical.weights.iter().enumerate() {
            add_row(vertical.first + offset as u32, *weight, &mut row)?;
        }
        for (x, horizontal) in horizontal.iter().enumerate() {
            let mut pixel = [0.0f32; 4];
            for (offset, weight) in horizontal.weights.iter().enumerate() {
                let input = row[horizontal.first as usize + offset];
                for channel in 0..4 {
                    pixel[channel] += input[channel] * weight;
                }
            }
            let alpha = pixel[3];
            if alpha > 0.0 && alpha < 1.0 - 1e-6 {
                for v in &mut pixel[..3] {
                    *v /= alpha;
                }
            }
            pixel[3] *= 255.0;
            output.put_pixel(
                x as u32,
                y,
                Rgba(pixel.map(|v| v.round().clamp(0.0, 255.0) as u8)),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scanlines_match_borrowed_crops_including_transparent_pixels() {
        for channels in [3, 4] {
            let bytes: Vec<u8> = (0..97 * 83 * channels)
                .map(|i| (i * 173 + i / 3) as u8)
                .collect();
            let image = if channels == 3 {
                DynamicImage::ImageRgb8(image::RgbImage::from_raw(97, 83, bytes).unwrap())
            } else {
                DynamicImage::ImageRgba8(RgbaImage::from_raw(97, 83, bytes).unwrap())
            };
            for (w, h) in [
                (83, 71),
                (82, 70),
                (83, 1),
                (1, 71),
                (1, 1),
                (23, 49),
                (7, 3),
            ] {
                let mut rows = image
                    .as_bytes()
                    .chunks_exact(97 * channels)
                    .skip(5)
                    .take(71);
                let from_rows = scanlines((83, 71), (w, h), channels, |dst| {
                    dst.copy_from_slice(&rows.next().unwrap()[7 * channels..90 * channels]);
                    Ok(())
                })
                .unwrap();
                assert!(rows.next().is_none());
                assert_eq!(from_rows, crop_resize(&image, (7, 5, 83, 71), w, h));
            }
        }
    }

    #[test]
    fn streamed_triangle_matches_reference_for_downscale_upscale_and_borrowed_crops() {
        let image = RgbaImage::from_fn(41, 33, |x, y| {
            Rgba([
                (x * 29 + y * 17) as u8,
                (x * 7 + y * 31) as u8,
                (x * y) as u8,
                255,
            ])
        });
        for (x, y, w, h) in [
            (0, 0, 41, 33),
            (7, 11, 17, 19),
            (0, 0, 1, 33),
            (0, 0, 41, 1),
        ] {
            let view = image.view(x, y, w, h);
            for (width, height) in [(w, h), (1, 1), (9, 7), (83, 61)] {
                let expected = image::imageops::resize(
                    &*view,
                    width,
                    height,
                    image::imageops::FilterType::Triangle,
                );
                let actual = resize(&*view, width, height);
                assert_eq!(actual, expected, "{w}x{h} -> {width}x{height}");
            }
        }
    }

    #[test]
    fn transparent_pixels_do_not_bleed_hidden_colors() {
        let source = RgbaImage::from_fn(2, 1, |x, _| {
            if x == 0 {
                Rgba([255, 0, 0, 0])
            } else {
                Rgba([0, 0, 255, 255])
            }
        });
        assert_eq!(resize(&source, 1, 1).get_pixel(0, 0).0, [0, 0, 255, 128]);
    }
    #[test]
    fn fitted_canvas_keeps_transparency_and_cell_padding() {
        let image = RgbaImage::from_pixel(19, 7, Rgba([33, 44, 55, 120]));
        let canvas = canvas(&image, 40, 20);
        assert_eq!(canvas.dimensions(), (40, 20));
        assert_eq!(canvas.get_pixel(20, 10), &Rgba([33, 44, 55, 120]));
        assert_eq!(canvas.get_pixel(20, 19), &Rgba([0, 0, 0, 0]));
    }

    #[test]
    fn rgb_and_grayscale_dispatch_preserve_crop_colors_without_rgba_source_copy() {
        let rgb =
            image::RgbImage::from_fn(19, 23, |x, y| image::Rgb([x as u8 * 11, y as u8 * 9, 77]));
        let gray = image::GrayImage::from_fn(19, 23, |x, y| image::Luma([(x * y) as u8]));
        for source in [DynamicImage::ImageRgb8(rgb), DynamicImage::ImageLuma8(gray)] {
            let expected = source.crop_imm(3, 5, 11, 17).to_rgba8();
            let expected =
                image::imageops::resize(&expected, 9, 13, image::imageops::FilterType::Triangle);
            assert_eq!(crop_resize(&source, (3, 5, 11, 17), 9, 13), expected);
        }
    }
}
