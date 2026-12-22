// SPDX-License-Identifier: 0BSD
use super::*;
impl Session {
    pub(super) fn save(&mut self, window: &Window, root: &Path) {
        if let Some(path) = platform::choose_file(
            window.handle,
            root,
            platform::FileDialogPurpose::SaveMapshot,
            &self.language,
        ) {
            let result = self
                .playback
                .mapshot()
                .and_then(|png| Ok(fs::write(&path, png)?));
            match result {
                Err(error) => platform::alert(
                    window.handle,
                    &self
                        .language
                        .message("notice.capture_failed", &[("error", &error.to_string())]),
                    &self.language,
                ),
                Ok(()) => self.saved_until = Some(Instant::now() + Duration::from_secs(2)),
            }
        }
        self.last = Instant::now();
    }

    pub(super) fn capture_map(&mut self, window: &Window, root: &Path) {
        let result = self
            .playback
            .mapshot()
            .map_err(|error| error.to_string())
            .and_then(|png| {
                write_capture(
                    self.capture
                        .maps
                        .as_deref()
                        .unwrap_or(&root.join("SavedLevels/Capture")),
                    "map",
                    &png,
                )
                .map_err(|error| error.to_string())
            });
        match result {
            Ok(()) => self.saved_until = Some(Instant::now() + Duration::from_secs(2)),
            Err(error) => platform::alert(
                window.handle,
                &self
                    .language
                    .message("notice.capture_failed", &[("error", &error)]),
                &self.language,
            ),
        }
    }

    pub(super) fn capture_screen(&mut self, window: &Window, root: &Path) {
        let (w, h) = window.size();
        if self.playback.graphics_name().is_none() || w <= 0 || h <= TOOLBAR_HEIGHT_PX {
            return;
        }
        let h = h - TOOLBAR_HEIGHT_PX;
        let pixels = self.playback.draw(w as usize, h as usize);
        if let Err(error) = save_screen(&self.capture, root, (w, h), pixels) {
            platform::alert(
                window.handle,
                &self
                    .language
                    .message("notice.capture_failed", &[("error", &error.to_string())]),
                &self.language,
            );
        }
    }
}

pub(super) fn save_screen(
    capture: &Capture,
    root: &Path,
    (w, h): (i32, i32),
    pixels: &[u32],
) -> Result<()> {
    let rgb: Vec<u8> = pixels
        .iter()
        .flat_map(|pixel| {
            let [_, r, g, b] = pixel.to_be_bytes();
            [r, g, b]
        })
        .collect();
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, w as u32, h as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&rgb)?;
    writer.finish()?;
    write_capture(
        capture
            .screenshots
            .as_deref()
            .unwrap_or(&root.join("Capture")),
        "screen",
        &bytes,
    )?;
    Ok(())
}
