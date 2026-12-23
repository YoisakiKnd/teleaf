//! Exercise the same local decode -> owned RGBA boundary as the frontend.
use nsh_core::{element::ImageSrc, prelude::*};
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};
use teleaf_core::{
    media::{DecodeJob, DecodeProfile, DecodedCache},
    staging::temporary_file,
};

#[component]
fn Formats() -> impl IntoElement {
    let index = signal(0usize);
    view()
        .flex_1()
        .child(
            view()
                .on_press(move || index.update(|n| *n += 1))
                .child(text("Next")),
        )
        .child(dynamic(move || {
            let i = index.get();
            let ext = ["png", "jpeg", "webp"].get(i).copied()?;
            let (file, handle) = temporary_file(ext).unwrap();
            drop(handle);
            ::image::RgbImage::from_pixel(48, 32, ::image::Rgb([80, 200, 140]))
                .save(&file.path)
                .unwrap();
            let mut cache = DecodedCache::new(DecodeProfile::Native);
            let decoded = cache
                .decode(&DecodeJob {
                    key: (1, 48, 32, Default::default()),
                    path: file.path.to_string_lossy().into_owned(),
                    context: (),
                })
                .unwrap();
            let pixels = decoded.image.to_rgba8();
            assert_eq!(pixels.dimensions(), (48, 32));
            Some(
                image(ImageSrc::rgba(48, 32, pixels.into_raw()))
                    .w(px(144.))
                    .h(px(96.))
                    .test_id(ext),
            )
        }))
}
#[test]
fn local_images_scale_and_unmount() -> Result<(), String> {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<Formats>())).unwrap();
    for ext in ["png", "jpeg", "webp"] {
        app.wait_for(ext)?;
        assert_eq!(
            app.screen().layout(ext)?.unwrap().bounds.size,
            Size::new(px(144.), px(96.))
        );
        app.press("Next")?;
        app.wait_for_gone(ext, std::time::Duration::from_secs(2))?;
    }
    Ok(())
}
