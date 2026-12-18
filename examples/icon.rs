//! Writes the app icon as a 32-bit BMP, for the macOS bundle:
//! `cargo run --example icon -- out.bmp [size]`.

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "klavion-icon.bmp".into());
    let n: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1024);
    let rgba = klavion::ui::icon::rgba(n);
    let size = 14 + 40 + n * n * 4;
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(n as i32).to_le_bytes());
    out.extend_from_slice(&(-(n as i32)).to_le_bytes()); // top-down rows
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for px in rgba.as_chunks::<4>().0 {
        out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
    }
    std::fs::write(&path, out).expect("write the icon");
    println!("wrote {path}");
}
