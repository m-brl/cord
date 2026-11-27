//! A QR code drawn with Unicode half blocks: two modules per character cell.

use qrcode::QrCode;
use qrcode::render::unicode::Dense1x2;

/// The code for `text`, ready to print, with a quiet zone. Dark modules are drawn light on
/// a dark terminal; phones read the inverted code too.
pub fn render_qr(text: &str) -> Option<String> {
    let code = QrCode::new(text.as_bytes()).ok()?;
    Some(
        code.render::<Dense1x2>()
            .dark_color(Dense1x2::Light)
            .light_color(Dense1x2::Dark)
            .quiet_zone(true)
            .build(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_a_square_code() {
        let drawing = render_qr("https://discord.com/ra/abc").unwrap();
        let lines: Vec<_> = drawing.lines().collect();
        assert!(lines.len() > 10);
        let width = lines[0].chars().count();
        assert!(lines.iter().all(|line| line.chars().count() == width));
        // Two modules per row: the code is about twice as wide as tall, in cells.
        assert!(width >= lines.len());
    }
}
