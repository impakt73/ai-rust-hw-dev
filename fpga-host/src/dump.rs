//! Memory dump requests for headless FPGA runs.
//!
//! A dump request captures a region of device memory after a program reports
//! success and writes it to disk as either a raw binary buffer (`.bin`) or an
//! RGB PNG image (`.png`) decoded from 32-bit little-endian XRGB8888 pixels.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// Bytes per pixel in the raw image memory layout (little-endian XRGB8888).
pub const IMAGE_PIXEL_BYTES: u32 = 4;

/// Raw memory buffer dump request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BufferDumpSpec {
    /// Address of the first byte to read.
    pub base_addr: u32,
    /// Number of bytes to read.
    pub size: u32,
    /// Destination file path (must have a `.bin` extension).
    pub output_path: PathBuf,
}

/// Image memory dump request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageDumpSpec {
    /// Address of the first pixel word to read.
    pub base_addr: u32,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in rows.
    pub height: u32,
    /// Row stride/pitch in bytes.
    pub stride: u32,
    /// Destination file path (must have a `.png` extension).
    pub output_path: PathBuf,
}

impl ImageDumpSpec {
    /// Number of bytes spanned by the image rows in memory.
    pub fn span_bytes(&self) -> Option<u32> {
        let row_bytes = self.width.checked_mul(IMAGE_PIXEL_BYTES)?;
        let trailing_rows = self.height.checked_sub(1)?;
        trailing_rows
            .checked_mul(self.stride)?
            .checked_add(row_bytes)
    }
}

/// A requested memory dump.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemoryDump {
    Buffer(BufferDumpSpec),
    Image(ImageDumpSpec),
}

impl MemoryDump {
    /// Parse a buffer dump specification (`BASE:SIZE:FILE`).
    pub fn parse_buffer(spec: &str) -> Result<Self, String> {
        let mut parts = spec.splitn(3, ':');
        let base = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:SIZE:FILE"))?;
        let size = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:SIZE:FILE"))?;
        let path = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:SIZE:FILE"))?;

        let base_addr = parse_u32_value("base address", base)?;
        let size = parse_u32_value("size", size)?;
        if size == 0 {
            return Err("Buffer dump size must be greater than zero".to_string());
        }
        validate_range(base_addr, size, "buffer dump")?;

        let output_path = validate_output_path(spec, path, "bin", "buffer dump")?;

        Ok(Self::Buffer(BufferDumpSpec {
            base_addr,
            size,
            output_path,
        }))
    }

    /// Parse an image dump specification (`BASE:WIDTH:HEIGHT:STRIDE:FILE`).
    pub fn parse_image(spec: &str) -> Result<Self, String> {
        let mut parts = spec.splitn(5, ':');
        let base = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:WIDTH:HEIGHT:STRIDE:FILE"))?;
        let width = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:WIDTH:HEIGHT:STRIDE:FILE"))?;
        let height = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:WIDTH:HEIGHT:STRIDE:FILE"))?;
        let stride = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:WIDTH:HEIGHT:STRIDE:FILE"))?;
        let path = parts
            .next()
            .ok_or_else(|| invalid_spec(spec, "BASE:WIDTH:HEIGHT:STRIDE:FILE"))?;

        let base_addr = parse_u32_value("base address", base)?;
        let width = parse_u32_value("width", width)?;
        let height = parse_u32_value("height", height)?;
        let stride = parse_u32_value("stride/pitch", stride)?;

        if width == 0 {
            return Err("Image dump width must be greater than zero".to_string());
        }
        if height == 0 {
            return Err("Image dump height must be greater than zero".to_string());
        }
        let row_bytes = width
            .checked_mul(IMAGE_PIXEL_BYTES)
            .ok_or_else(|| format!("Image dump row size overflow for width {width}"))?;
        if stride < row_bytes {
            return Err(format!(
                "Image dump stride/pitch {stride} is smaller than row size {row_bytes} (width {width} * {IMAGE_PIXEL_BYTES} bytes per pixel)"
            ));
        }

        let output_path = validate_output_path(spec, path, "png", "image dump")?;
        let dump = ImageDumpSpec {
            base_addr,
            width,
            height,
            stride,
            output_path,
        };
        let span = dump.span_bytes().ok_or_else(|| {
            format!("Image dump dimensions overflow: {width}x{height}, stride {stride}")
        })?;
        validate_range(base_addr, span, "image dump")?;

        Ok(Self::Image(dump))
    }
}

/// Parse a buffer dump CLI specification (`BASE:SIZE:FILE`).
pub fn parse_buffer_dump_spec(spec: &str) -> Result<BufferDumpSpec, String> {
    match MemoryDump::parse_buffer(spec)? {
        MemoryDump::Buffer(spec) => Ok(spec),
        MemoryDump::Image(_) => unreachable!("parse_buffer must return a buffer dump"),
    }
}

/// Parse an image dump CLI specification (`BASE:WIDTH:HEIGHT:STRIDE:FILE`).
pub fn parse_image_dump_spec(spec: &str) -> Result<ImageDumpSpec, String> {
    match MemoryDump::parse_image(spec)? {
        MemoryDump::Image(spec) => Ok(spec),
        MemoryDump::Buffer(_) => unreachable!("parse_image must return an image dump"),
    }
}

/// Write raw buffer bytes to disk.
pub fn write_buffer_dump(path: &Path, data: &[u8]) -> Result<(), String> {
    fs::write(path, data)
        .map_err(|e| format!("Failed to write buffer dump {}: {e}", path.display()))
}

/// Convert XRGB8888 little-endian image memory to packed RGB pixel bytes.
pub fn image_memory_to_rgb(spec: &ImageDumpSpec, data: &[u8]) -> Result<Vec<u8>, String> {
    let span = spec
        .span_bytes()
        .ok_or_else(|| "Image dump dimensions overflow".to_string())? as usize;
    if data.len() != span {
        return Err(format!(
            "Image dump memory size mismatch: expected {span} bytes, got {} bytes",
            data.len()
        ));
    }

    let pixel_count = (spec.width as usize)
        .checked_mul(spec.height as usize)
        .ok_or_else(|| "Image dump pixel count overflow".to_string())?;
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    let row_bytes = spec.width as usize * IMAGE_PIXEL_BYTES as usize;
    for y in 0..spec.height as usize {
        let row_start = y * spec.stride as usize;
        let row = &data[row_start..row_start + row_bytes];
        for pixel in row.as_chunks::<{ IMAGE_PIXEL_BYTES as usize }>().0 {
            // Stored as little-endian XRGB8888: bytes are B, G, R, X.
            rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
    }
    Ok(rgb)
}

/// Encode packed 8-bit RGB pixels as a PNG byte stream.
pub fn encode_png_rgb(width: u32, height: u32, rgb: &[u8]) -> Result<Vec<u8>, String> {
    let mut png_bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png_bytes, width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("Failed to write PNG header: {e}"))?;
        writer
            .write_image_data(rgb)
            .map_err(|e| format!("Failed to write PNG image data: {e}"))?;
        writer
            .finish()
            .map_err(|e| format!("Failed to finish PNG image: {e}"))?;
    }
    Ok(png_bytes)
}

/// Convert XRGB8888 image memory to RGB and write it as a PNG file.
pub fn write_image_dump(path: &Path, spec: &ImageDumpSpec, data: &[u8]) -> Result<(), String> {
    let rgb = image_memory_to_rgb(spec, data)?;
    let png_bytes = encode_png_rgb(spec.width, spec.height, &rgb)?;
    fs::write(path, png_bytes)
        .map_err(|e| format!("Failed to write image dump {}: {e}", path.display()))
}

fn invalid_spec(spec: &str, expected: &str) -> String {
    format!("Invalid dump specification '{spec}': expected {expected}")
}

fn parse_u32_value(field: &str, raw: &str) -> Result<u32, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(format!("Invalid {field}: value is empty"));
    }
    let parsed = if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u32::from_str_radix(hex, 16)
    } else {
        trimmed.parse::<u32>()
    };
    parsed
        .map_err(|e| format!("Invalid {field} '{raw}': expected decimal or 0x-prefixed hex ({e})"))
}

fn validate_range(base_addr: u32, size: u32, description: &str) -> Result<(), String> {
    if size == 0 {
        return Err(format!("{description} size must be greater than zero"));
    }
    let last_offset = size - 1;
    base_addr.checked_add(last_offset).ok_or_else(|| {
        format!("{description} range 0x{base_addr:08x}+0x{size:x} overflows 32-bit address space")
    })?;
    Ok(())
}

fn validate_output_path(
    spec: &str,
    path: &str,
    expected_extension: &str,
    description: &str,
) -> Result<PathBuf, String> {
    if path.is_empty() {
        return Err(format!(
            "Invalid {description} specification '{spec}': output path is empty"
        ));
    }
    let output_path = PathBuf::from(path);
    let extension = output_path.extension().and_then(OsStr::to_str);
    if !extension.is_some_and(|ext| ext.eq_ignore_ascii_case(expected_extension)) {
        return Err(format!(
            "Invalid {description} output path '{}': expected a .{expected_extension} file",
            output_path.display()
        ));
    }
    Ok(output_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_png_rgb(png_bytes: &[u8]) -> (u32, u32, Vec<u8>) {
        let decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
        let mut reader = decoder.read_info().expect("valid PNG header");
        let mut buf = vec![0u8; reader.output_buffer_size().expect("buffer size")];
        let info = reader.next_frame(&mut buf).expect("valid PNG frame");
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    #[test]
    fn parses_buffer_spec_with_hex_and_decimal_values() {
        let dump = MemoryDump::parse_buffer("0x10100000:0x100:out.bin").unwrap();
        assert_eq!(
            dump,
            MemoryDump::Buffer(BufferDumpSpec {
                base_addr: 0x1010_0000,
                size: 0x100,
                output_path: PathBuf::from("out.bin"),
            })
        );

        let dump = MemoryDump::parse_buffer("0x70000000:256:dir/name.bin").unwrap();
        let MemoryDump::Buffer(spec) = dump else {
            unreachable!();
        };
        assert_eq!(spec.output_path, PathBuf::from("dir/name.bin"));
    }

    #[test]
    fn rejects_invalid_buffer_specs() {
        for spec in [
            "0x10100000:0x100",
            "notanumber:0x100:out.bin",
            "0x10100000:0:out.bin",
            "0x10100000:0x100:out.png",
            "0x10100000:0x100:",
            "0xffffffff:2:out.bin",
        ] {
            assert!(MemoryDump::parse_buffer(spec).is_err(), "spec: {spec}");
        }
    }

    #[test]
    fn parses_image_spec() {
        let dump = MemoryDump::parse_image("0x10100000:256:224:1024:frame.png").unwrap();
        assert_eq!(
            dump,
            MemoryDump::Image(ImageDumpSpec {
                base_addr: 0x1010_0000,
                width: 256,
                height: 224,
                stride: 1024,
                output_path: PathBuf::from("frame.png"),
            })
        );
        let MemoryDump::Image(spec) = dump else {
            unreachable!();
        };
        assert_eq!(spec.span_bytes(), Some(224 * 1024));
    }

    #[test]
    fn accepts_padded_and_hex_image_specs() {
        let dump = MemoryDump::parse_image("0x10100000:0x10:0x2:0x50:dir/frame.PNG").unwrap();
        let MemoryDump::Image(spec) = dump else {
            unreachable!();
        };
        assert_eq!(spec.width, 16);
        assert_eq!(spec.height, 2);
        assert_eq!(spec.stride, 0x50);
        assert_eq!(spec.span_bytes(), Some(0x50 + 0x40));
    }

    #[test]
    fn rejects_invalid_image_specs() {
        for spec in [
            "0x10100000:256:224:1024",
            "0x10100000:0:224:1024:frame.png",
            "0x10100000:256:0:1024:frame.png",
            "0x10100000:256:224:1023:frame.png",
            "0x10100000:256:224:1024:frame.bin",
            "0x10100000:256:224:1024:",
            "0xffffffff:2:2:8:frame.png",
        ] {
            assert!(MemoryDump::parse_image(spec).is_err(), "spec: {spec}");
        }
    }

    #[test]
    fn converts_xrgb8888_memory_to_rgb_with_stride_padding() {
        let spec = ImageDumpSpec {
            base_addr: 0,
            width: 2,
            height: 2,
            stride: 12,
            output_path: PathBuf::from("unused.png"),
        };
        // Pixels are stored as B, G, R, X with 4 bytes of row padding
        // between rows; the trailing row padding is not part of the span.
        let memory = [
            0x03, 0x02, 0x01, 0x00, 0x06, 0x05, 0x04, 0x00, 0xAA, 0xAA, 0xAA, 0xAA, 0x09, 0x08,
            0x07, 0x00, 0x0C, 0x0B, 0x0A, 0x00,
        ];
        let rgb = image_memory_to_rgb(&spec, &memory).unwrap();
        assert_eq!(rgb, vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
    }

    #[test]
    fn png_round_trip_preserves_rgb_pixels() {
        let spec = ImageDumpSpec {
            base_addr: 0,
            width: 2,
            height: 1,
            stride: 8,
            output_path: PathBuf::from("unused.png"),
        };
        let memory = [
            0x00, 0x00, 0xFF, 0x00, // red
            0xFF, 0x00, 0x00, 0x00, // blue
        ];
        let rgb = image_memory_to_rgb(&spec, &memory).unwrap();
        let encoded = encode_png_rgb(spec.width, spec.height, &rgb).unwrap();
        assert_eq!(&encoded[..8], b"\x89PNG\r\n\x1a\n");
        let (width, height, decoded) = decode_png_rgb(&encoded);
        assert_eq!((width, height), (2, 1));
        assert_eq!(decoded, vec![255, 0, 0, 0, 0, 255]);
    }

    #[test]
    fn image_write_checks_memory_length() {
        let spec = ImageDumpSpec {
            base_addr: 0,
            width: 2,
            height: 1,
            stride: 8,
            output_path: PathBuf::from("unused.png"),
        };
        assert!(image_memory_to_rgb(&spec, &[0u8; 4]).is_err());
    }
}
