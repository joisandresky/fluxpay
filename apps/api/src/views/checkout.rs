use std::fmt::Write;

use qrcode::{Color, QrCode, types::QrError};

pub const PAGE: &str = include_str!("checkout.html");

pub fn qr_svg(reference: &str) -> Result<String, QrError> {
    let code = QrCode::new(format!("FLUXPAY-SANDBOX:{reference}"))?;
    let width = code.width();
    let mut svg = format!(
        "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 {0} {0}' shape-rendering='crispEdges'><rect width='100%' height='100%' fill='white'/><path d='",
        width + 8
    );
    for (index, color) in code.to_colors().into_iter().enumerate() {
        if color == Color::Dark {
            write!(
                &mut svg,
                "M{} {}h1v1h-1z",
                index % width + 4,
                index / width + 4
            )
            .unwrap();
        }
    }
    svg.push_str("'/></svg>");

    Ok(svg)
}
