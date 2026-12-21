//! MP3 header inspection and comparison.
//!
//! The parser walks MPEG audio frames, skips ID3v2/ID3v1 tags, and derives
//! version, layer, sample rate, channels, bitrate, frame count and duration.
//! A Xing/Info/VBRI header is detected so VBR files are labelled correctly.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, IoContext, Result};

/// Common textual ID3 fields shown next to the MPEG audio properties.
///
/// ID3v2.2/2.3/2.4 text frames and the ID3v1 fallback are mapped to these
/// fields. The values are display strings: frame-internal details such as
/// numeric genre indexes and "3/10" track numbers are preserved as stored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Id3Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track: Option<String>,
    pub disc: Option<String>,
    pub year: Option<String>,
    pub genre: Option<String>,
    pub composer: Option<String>,
    /// Summary of the first embedded APIC (v2.3/v2.4) or PIC (v2.2) picture.
    pub picture: Option<String>,
    /// Raw image bytes of that first picture, available for local previews.
    /// Deliberately omitted from reports and serialized JSON.
    #[serde(skip)]
    pub picture_bytes: Option<Vec<u8>>,
}

impl Id3Tags {
    /// Ordered labels and values used by both tag comparison and the MP3 view.
    pub fn fields(&self) -> [(&'static str, Option<&str>); 10] {
        [
            ("ID3 title", self.title.as_deref()),
            ("ID3 artist", self.artist.as_deref()),
            ("ID3 album", self.album.as_deref()),
            ("ID3 album artist", self.album_artist.as_deref()),
            ("ID3 track", self.track.as_deref()),
            ("ID3 disc", self.disc.as_deref()),
            ("ID3 year", self.year.as_deref()),
            ("ID3 genre", self.genre.as_deref()),
            ("ID3 composer", self.composer.as_deref()),
            ("ID3 picture", self.picture.as_deref()),
        ]
    }

    pub fn is_empty(&self) -> bool {
        self.fields().iter().all(|(_, value)| value.is_none())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mp3Info {
    /// "MPEG-1", "MPEG-2" or "MPEG-2.5".
    pub version: String,
    /// "Layer I", "Layer II" or "Layer III".
    pub layer: String,
    pub sample_rate: u32,
    pub channels: u8,
    /// Bitrate of the first audio frame in kbit/s.
    pub bitrate_kbps: u32,
    /// Total audio bytes divided by duration, in kbit/s.
    pub average_bitrate_kbps: f64,
    pub frames: usize,
    pub samples: u64,
    pub duration_seconds: f64,
    pub is_vbr: bool,
    /// "Xing" (VBR), "Info" (CBR) or "VBRI" if present in the first frame.
    pub vbr_header: Option<String>,
    /// Total frame count declared by a Xing/Info header, when present.
    pub declared_frames: Option<usize>,
    pub id3v2_bytes: usize,
    pub has_id3v1: bool,
    #[serde(default)]
    pub id3: Id3Tags,
    pub file_size: usize,
}

impl Mp3Info {
    pub fn duration_ms(&self) -> u64 {
        (self.duration_seconds * 1000.0).round() as u64
    }

    pub fn bitrate_mode(&self) -> &'static str {
        if self.is_vbr { "VBR" } else { "CBR/ABR" }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mp3Comparison {
    pub left: Mp3Info,
    pub right: Mp3Info,
    pub differences: Vec<String>,
    pub duration_delta_seconds: f64,
}

impl Mp3Comparison {
    pub fn is_identical(&self) -> bool {
        self.differences.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MpegVersion {
    Mpeg1,
    Mpeg2,
    Mpeg25,
}

impl MpegVersion {
    fn label(self) -> &'static str {
        match self {
            MpegVersion::Mpeg1 => "MPEG-1",
            MpegVersion::Mpeg2 => "MPEG-2",
            MpegVersion::Mpeg25 => "MPEG-2.5",
        }
    }

    fn sample_rate_index(self) -> usize {
        match self {
            MpegVersion::Mpeg1 => 0,
            MpegVersion::Mpeg2 => 1,
            MpegVersion::Mpeg25 => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Layer {
    Layer1,
    Layer2,
    Layer3,
}

impl Layer {
    fn label(self) -> &'static str {
        match self {
            Layer::Layer1 => "Layer I",
            Layer::Layer2 => "Layer II",
            Layer::Layer3 => "Layer III",
        }
    }

    fn index(self) -> usize {
        match self {
            Layer::Layer1 => 0,
            Layer::Layer2 => 1,
            Layer::Layer3 => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FrameHeader {
    version: MpegVersion,
    layer: Layer,
    bitrate_kbps: u32,
    sample_rate: u32,
    padding: bool,
    channels: u8,
    frame_length: usize,
    samples_per_frame: u32,
}

const SAMPLE_RATES: [[u32; 3]; 3] = [
    [44_100, 48_000, 32_000],
    [22_050, 24_000, 16_000],
    [11_025, 12_000, 8_000],
];

const BITRATES_V1: [[u32; 15]; 3] = [
    [
        0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
    ],
    [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
    ],
    [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ],
];

const BITRATES_V2: [[u32; 15]; 3] = [
    [
        0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
    ],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
];

fn parse_frame_header(bytes: &[u8]) -> Option<FrameHeader> {
    if bytes.len() < 4 {
        return None;
    }
    let word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    if word & 0xFFE0_0000 != 0xFFE0_0000 {
        return None; // Missing frame sync (11 set bits).
    }
    let version_bits = (word >> 19) & 0b11;
    let version = match version_bits {
        0b00 => MpegVersion::Mpeg25,
        0b10 => MpegVersion::Mpeg2,
        0b11 => MpegVersion::Mpeg1,
        _ => return None,
    };
    let layer_bits = (word >> 17) & 0b11;
    let layer = match layer_bits {
        0b01 => Layer::Layer3,
        0b10 => Layer::Layer2,
        0b11 => Layer::Layer1,
        _ => return None,
    };
    let bitrate_index = ((word >> 12) & 0xF) as usize;
    let sample_rate_index = ((word >> 10) & 0b11) as usize;
    if bitrate_index == 0 || bitrate_index == 15 || sample_rate_index == 3 {
        return None;
    }
    let is_v1 = matches!(version, MpegVersion::Mpeg1);
    let bitrate_kbps = if is_v1 {
        BITRATES_V1[layer.index()][bitrate_index]
    } else {
        BITRATES_V2[layer.index()][bitrate_index]
    };
    if bitrate_kbps == 0 {
        return None;
    }
    let sample_rate = SAMPLE_RATES[version.sample_rate_index()][sample_rate_index];
    let padding = (word >> 9) & 1 == 1;
    let channels = if (word >> 6) & 0b11 == 0b11 { 1 } else { 2 };
    let bitrate = bitrate_kbps * 1000;
    let frame_length = match layer {
        Layer::Layer1 => ((12 * bitrate / sample_rate) + u32::from(padding)) as usize * 4,
        Layer::Layer2 => (144 * bitrate / sample_rate + u32::from(padding)) as usize,
        Layer::Layer3 => {
            let coefficient = if is_v1 { 144 } else { 72 };
            (coefficient * bitrate / sample_rate + u32::from(padding)) as usize
        }
    };
    if frame_length < 4 {
        return None;
    }
    let samples_per_frame = match layer {
        Layer::Layer1 => 384,
        Layer::Layer2 => 1152,
        Layer::Layer3 if is_v1 => 1152,
        Layer::Layer3 => 576,
    };
    Some(FrameHeader {
        version,
        layer,
        bitrate_kbps,
        sample_rate,
        padding,
        channels,
        frame_length,
        samples_per_frame,
    })
}

fn synchsafe(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 4 || bytes.iter().any(|byte| byte & 0x80 != 0) {
        return None;
    }
    Some(
        ((bytes[0] as usize) << 21)
            | ((bytes[1] as usize) << 14)
            | ((bytes[2] as usize) << 7)
            | bytes[3] as usize,
    )
}

/// Returns the byte length of leading ID3v2 tag(s).
fn id3v2_prefix_len(data: &[u8]) -> usize {
    let mut offset = 0_usize;
    loop {
        let rest = &data[offset..];
        if rest.len() < 10 || &rest[..3] != b"ID3" {
            return offset;
        }
        let Some(size) = synchsafe(&rest[6..10]) else {
            return offset;
        };
        let footer = rest[5] & 0x10 != 0;
        let total = 10 + size + usize::from(footer) * 10;
        if offset + total > data.len() || total == 0 {
            return offset;
        }
        offset += total;
    }
}

fn parse_vbr_header(frame: &[u8], header: &FrameHeader) -> (Option<String>, Option<usize>) {
    let side_info_size = match (header.version, header.channels) {
        (MpegVersion::Mpeg1, 1) => 17,
        (MpegVersion::Mpeg1, _) => 32,
        (_, 1) => 9,
        (_, _) => 17,
    };
    let xing_offset = 4 + side_info_size;
    if let Some(tag) = frame.get(xing_offset..xing_offset + 4)
        && (tag == b"Xing" || tag == b"Info")
        && frame.len() >= xing_offset + 8
    {
        let name = if tag == b"Xing" { "Xing" } else { "Info" };
        let mut cursor = xing_offset + 8;
        let flags = u32::from_be_bytes([
            frame[xing_offset + 4],
            frame[xing_offset + 5],
            frame[xing_offset + 6],
            frame[xing_offset + 7],
        ]);
        let mut declared = None;
        if flags & 1 != 0 {
            if frame.len() >= cursor + 4 {
                declared = Some(u32::from_be_bytes([
                    frame[cursor],
                    frame[cursor + 1],
                    frame[cursor + 2],
                    frame[cursor + 3],
                ]) as usize);
            }
            cursor += 4;
        }
        let _ = cursor;
        return (Some(name.to_owned()), declared);
    }
    // Fraunhofer VBRI header sits at a fixed offset 36 after the frame header.
    if frame.len() >= 36 + 26 && &frame[36..40] == b"VBRI" {
        let declared = u32::from_be_bytes([frame[46], frame[47], frame[48], frame[49]]) as usize;
        return (Some("VBRI".to_owned()), Some(declared));
    }
    (None, None)
}

fn remove_unsynchronisation(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        result.push(bytes[index]);
        if bytes[index] == 0xFF && bytes.get(index + 1) == Some(&0x00) {
            index += 2;
        } else {
            index += 1;
        }
    }
    result
}

fn decode_id3_string(bytes: &[u8], encoding: u8) -> Option<String> {
    let text = match encoding {
        0 => {
            let end = bytes
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(bytes.len());
            bytes[..end].iter().map(|byte| *byte as char).collect()
        }
        1 | 2 => {
            let (body, little_endian) = if encoding == 1 {
                if bytes.starts_with(&[0xFF, 0xFE]) {
                    (&bytes[2..], true)
                } else if bytes.starts_with(&[0xFE, 0xFF]) {
                    (&bytes[2..], false)
                } else {
                    (bytes, false)
                }
            } else {
                (bytes, false)
            };
            let units = body
                .chunks_exact(2)
                .map(|pair| {
                    if little_endian {
                        u16::from_le_bytes([pair[0], pair[1]])
                    } else {
                        u16::from_be_bytes([pair[0], pair[1]])
                    }
                })
                .take_while(|unit| *unit != 0)
                .collect::<Vec<_>>();
            String::from_utf16_lossy(&units)
        }
        3 => {
            let end = bytes
                .iter()
                .position(|byte| *byte == 0)
                .unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        }
        _ => return None,
    };
    let trimmed = text.trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn decode_id3_text_frame(payload: &[u8]) -> Option<String> {
    let (encoding, text) = payload.split_first()?;
    decode_id3_string(text, *encoding)
}

fn id3_field_slot<'a>(tags: &'a mut Id3Tags, frame_id: &str) -> Option<&'a mut Option<String>> {
    match frame_id {
        "TT2" | "TIT2" => Some(&mut tags.title),
        "TP1" | "TPE1" => Some(&mut tags.artist),
        "TAL" | "TALB" => Some(&mut tags.album),
        "TP2" | "TPE2" => Some(&mut tags.album_artist),
        "TRK" | "TRCK" => Some(&mut tags.track),
        "TPA" | "TPOS" => Some(&mut tags.disc),
        "TYE" | "TYER" | "TDRC" => Some(&mut tags.year),
        "TCO" | "TCON" => Some(&mut tags.genre),
        "TCM" | "TCOM" => Some(&mut tags.composer),
        _ => None,
    }
}

fn id3_picture_kind(picture_type: u8) -> &'static str {
    match picture_type {
        0x00 => "Other",
        0x01 => "32×32 file icon",
        0x02 => "Other file icon",
        0x03 => "Front cover",
        0x04 => "Back cover",
        0x05 => "Leaflet page",
        0x06 => "Media",
        0x07 => "Lead artist",
        0x08 => "Artist",
        0x09 => "Conductor",
        0x0A => "Band",
        0x0B => "Composer",
        0x0C => "Lyricist",
        0x0D => "Recording location",
        0x0E => "During recording",
        0x0F => "During performance",
        0x10 => "Video screen capture",
        0x11 => "Illustration",
        0x12 => "Band logo",
        0x13 => "Publisher logo",
        _ => "Unknown picture type",
    }
}

/// Number of bytes occupied by an ID3 description including its terminator.
fn id3_description_length(bytes: &[u8], encoding: u8) -> Option<usize> {
    if matches!(encoding, 1 | 2) {
        let mut position = 0_usize;
        while position + 1 < bytes.len() {
            if bytes[position] == 0 && bytes[position + 1] == 0 {
                return Some(position + 2);
            }
            position += 2;
        }
        (!bytes.is_empty()).then_some(bytes.len())
    } else {
        bytes
            .iter()
            .position(|byte| *byte == 0)
            .map(|position| position + 1)
            .or(Some(bytes.len()))
    }
}

/// Parses the payload of an ID3v2.2 PIC or ID3v2.3/2.4 APIC frame into a
/// compact comparison label and its raw image bytes. Only the first picture
/// of a tag is retained.
fn decode_id3_picture(payload: &[u8], major: u8) -> Option<(String, Vec<u8>)> {
    let (&encoding, rest) = payload.split_first()?;
    if encoding > 3 {
        return None;
    }
    let (mime, rest) = if major == 2 {
        if rest.len() < 4 {
            return None;
        }
        let format = &rest[..3];
        let mime = match format {
            b"JPG" => "image/jpeg".to_owned(),
            b"PNG" => "image/png".to_owned(),
            b"GIF" => "image/gif".to_owned(),
            b"BMP" => "image/bmp".to_owned(),
            other => {
                let label = String::from_utf8_lossy(other).trim().to_ascii_lowercase();
                if label.is_empty() {
                    "application/octet-stream".to_owned()
                } else {
                    label
                }
            }
        };
        (mime, &rest[3..])
    } else {
        let separator = rest.iter().position(|byte| *byte == 0)?;
        let label = String::from_utf8_lossy(&rest[..separator])
            .trim()
            .to_ascii_lowercase();
        let mime = if label.is_empty() {
            "application/octet-stream".to_owned()
        } else {
            label
        };
        (mime, &rest[separator + 1..])
    };
    let (&picture_type, rest) = rest.split_first()?;
    let description_length = id3_description_length(rest, encoding)?;
    if description_length > rest.len() {
        return None;
    }
    let description = decode_id3_string(&rest[..description_length], encoding);
    let data = &rest[description_length..];
    if data.is_empty() {
        return None;
    }
    let dimensions = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .ok()
        .and_then(|reader| reader.into_dimensions().ok());
    let mut parts = vec![
        id3_picture_kind(picture_type).to_owned(),
        mime,
        dimensions
            .map(|(width, height)| format!("{width}×{height}"))
            .unwrap_or_else(|| "unknown size".to_owned()),
        format!("{} bytes", data.len()),
        format!("CRC32 {:08x}", crc32fast::hash(data)),
    ];
    if let Some(description) = description {
        parts.push(format!("description: {description}"));
    }
    Some((parts.join(" · "), data.to_vec()))
}

fn parse_id3v2_frames(major: u8, flags: u8, body: &[u8], tags: &mut Id3Tags) {
    let mut position = 0_usize;
    if major >= 3 && flags & 0x40 != 0 && body.len() >= 4 {
        let extended_size = if major == 4 {
            synchsafe(&body[..4]).unwrap_or(0)
        } else {
            4 + u32::from_be_bytes([body[0], body[1], body[2], body[3]]) as usize
        };
        if extended_size > body.len() {
            return;
        }
        position = extended_size.max(4);
    }
    while position < body.len() {
        if body[position] == 0 {
            break;
        }
        let (id_len, header_len) = if major == 2 { (3, 6) } else { (4, 10) };
        if position + header_len > body.len() {
            break;
        }
        let id_bytes = &body[position..position + id_len];
        if id_bytes.iter().any(|byte| !byte.is_ascii_alphanumeric()) {
            break;
        }
        let Ok(frame_id) = std::str::from_utf8(id_bytes) else {
            break;
        };
        let frame_id = frame_id.trim_end_matches('\0');
        let frame_size = if major == 2 {
            ((body[position + 3] as usize) << 16)
                | ((body[position + 4] as usize) << 8)
                | body[position + 5] as usize
        } else if major == 4 {
            let Some(size) = synchsafe(&body[position + 4..position + 8]) else {
                break;
            };
            size
        } else {
            u32::from_be_bytes([
                body[position + 4],
                body[position + 5],
                body[position + 6],
                body[position + 7],
            ]) as usize
        };
        let data_start = position + header_len;
        let Some(data_end) = data_start.checked_add(frame_size) else {
            break;
        };
        if data_end > body.len() || frame_size == 0 {
            break;
        }
        let mut payload = &body[data_start..data_end];
        if major >= 3 {
            let format_flags = body[position + 9];
            let mut skip = 0_usize;
            if major == 3 {
                if format_flags & 0x20 != 0 {
                    skip += 1;
                }
                if format_flags & 0x40 != 0 || format_flags & 0x80 != 0 {
                    position = data_end;
                    continue;
                }
            } else {
                if format_flags & 0x40 != 0 {
                    skip += 1;
                }
                if format_flags & 0x04 != 0 {
                    position = data_end;
                    continue;
                }
                if format_flags & 0x01 != 0 {
                    skip += 4;
                }
            }
            if skip > payload.len() {
                position = data_end;
                continue;
            }
            payload = &payload[skip..];
        }
        if let Some(value) = decode_id3_text_frame(payload)
            && let Some(slot) = id3_field_slot(tags, frame_id)
            && slot.is_none()
        {
            *slot = Some(value);
        }
        if tags.picture.is_none()
            && ((major == 2 && frame_id == "PIC") || (major >= 3 && frame_id == "APIC"))
            && let Some((summary, data)) = decode_id3_picture(payload, major)
        {
            tags.picture = Some(summary);
            tags.picture_bytes = Some(data);
        }
        position = data_end;
    }
}

fn id3v1_text(bytes: &[u8]) -> Option<String> {
    let text: String = bytes
        .iter()
        .take_while(|byte| **byte != 0)
        .map(|byte| *byte as char)
        .collect();
    let trimmed = text.trim().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn parse_id3v1_tags(data: &[u8]) -> Id3Tags {
    let mut tags = Id3Tags::default();
    if data.len() < 128 {
        return tags;
    }
    let block = &data[data.len() - 128..];
    if &block[..3] != b"TAG" {
        return tags;
    }
    tags.title = id3v1_text(&block[3..33]);
    tags.artist = id3v1_text(&block[33..63]);
    tags.album = id3v1_text(&block[63..93]);
    tags.year = id3v1_text(&block[93..97]);
    if block[125] == 0 && block[126] != 0 {
        tags.track = Some(block[126].to_string());
    }
    if block[127] != 255 {
        tags.genre = Some(format!("ID3v1 genre {}", block[127]));
    }
    tags
}

/// Reads leading ID3v2 tags, falling back to an ID3v1 suffix when no
/// textual ID3v2 fields are present. Unknown or malformed frames are skipped.
fn parse_id3_tags(data: &[u8]) -> Id3Tags {
    let mut tags = Id3Tags::default();
    let mut offset = 0_usize;
    let mut found_id3v2 = false;
    loop {
        let rest = &data[offset..];
        if rest.len() < 10 || &rest[..3] != b"ID3" {
            break;
        }
        let major = rest[3];
        if !(2..=4).contains(&major) {
            break;
        }
        let Some(size) = synchsafe(&rest[6..10]) else {
            break;
        };
        let footer = rest[5] & 0x10 != 0;
        let total = 10 + size + usize::from(footer) * 10;
        if size == 0 || offset + total > data.len() {
            break;
        }
        found_id3v2 = true;
        let mut body = rest[10..10 + size].to_vec();
        if rest[5] & 0x80 != 0 {
            body = remove_unsynchronisation(&body);
        }
        parse_id3v2_frames(major, rest[5], &body, &mut tags);
        offset += total;
    }
    if !found_id3v2 || tags.is_empty() {
        let v1 = parse_id3v1_tags(data);
        if tags.is_empty() {
            return v1;
        }
    }
    tags
}

/// Inspects an in-memory MP3 stream.
pub fn inspect_mp3(data: &[u8]) -> Result<Mp3Info> {
    let id3v2_bytes = id3v2_prefix_len(data);
    let has_id3v1 = data.len() >= 128 && &data[data.len() - 128..data.len() - 125] == b"TAG";
    let audio_end = data.len() - if has_id3v1 { 128 } else { 0 };
    if id3v2_bytes >= audio_end {
        return Err(Error::Message("no MPEG audio frames found".to_owned()));
    }

    let mut first: Option<(usize, FrameHeader)> = None;
    let mut cursor = id3v2_bytes;
    while cursor + 4 <= audio_end {
        if let Some(header) = parse_frame_header(&data[cursor..audio_end]) {
            let next = cursor + header.frame_length;
            if next + 4 <= audio_end {
                if parse_frame_header(&data[next..audio_end]).is_some() {
                    first = Some((cursor, header));
                    break;
                }
            } else if next <= audio_end + 1 {
                first = Some((cursor, header));
                break;
            }
        }
        cursor += 1;
    }
    let Some((first_offset, first_header)) = first else {
        return Err(Error::Message(
            "no valid MPEG audio frames found".to_owned(),
        ));
    };

    let mut frames = 0_usize;
    let mut samples = 0_u64;
    let mut position = first_offset;
    let mut bitrates_seen_high = first_header.bitrate_kbps;
    let mut bitrates_seen_low = first_header.bitrate_kbps;
    let mut counted_audio_bytes = 0_usize;

    // First frame for VBR header detection.
    let first_frame_end = (first_offset + first_header.frame_length).min(data.len());
    let (vbr_header, declared_frames) =
        parse_vbr_header(&data[first_offset..first_frame_end], &first_header);

    while position + 4 <= audio_end {
        let Some(header) = parse_frame_header(&data[position..audio_end]) else {
            // Search for the next plausible frame, skipping padding/junk.
            let mut resync = position + 1;
            let mut found = None;
            while resync + 4 <= audio_end {
                if let Some(candidate) = parse_frame_header(&data[resync..audio_end]) {
                    let next = resync + candidate.frame_length;
                    if next + 4 > audio_end || parse_frame_header(&data[next..audio_end]).is_some()
                    {
                        found = Some(resync);
                        break;
                    }
                }
                resync += 1;
            }
            match found {
                Some(next) => {
                    position = next;
                    continue;
                }
                None => break,
            }
        };
        if position + header.frame_length > audio_end {
            break;
        }
        frames += 1;
        samples += u64::from(header.samples_per_frame);
        bitrates_seen_high = bitrates_seen_high.max(header.bitrate_kbps);
        bitrates_seen_low = bitrates_seen_low.min(header.bitrate_kbps);
        counted_audio_bytes += header.frame_length;
        position += header.frame_length;
    }
    if frames == 0 {
        return Err(Error::Message(
            "no valid MPEG audio frames found".to_owned(),
        ));
    }

    let duration_seconds = samples as f64 / first_header.sample_rate as f64;
    let average_bitrate_kbps = if duration_seconds > 0.0 {
        (counted_audio_bytes as f64 * 8.0 / duration_seconds) / 1000.0
    } else {
        0.0
    };
    let is_vbr = vbr_header.as_deref() == Some("Xing")
        || vbr_header.as_deref() == Some("VBRI")
        || bitrates_seen_high != bitrates_seen_low;
    let id3 = parse_id3_tags(data);
    Ok(Mp3Info {
        version: first_header.version.label().to_owned(),
        layer: first_header.layer.label().to_owned(),
        sample_rate: first_header.sample_rate,
        channels: first_header.channels,
        bitrate_kbps: first_header.bitrate_kbps,
        average_bitrate_kbps,
        frames,
        samples,
        duration_seconds,
        is_vbr,
        vbr_header,
        declared_frames,
        id3v2_bytes,
        has_id3v1,
        id3,
        file_size: data.len(),
    })
}

/// Reads and inspects an MP3 file.
pub fn inspect_mp3_file(path: &Path) -> Result<Mp3Info> {
    let bytes = std::fs::read(path).with_path(path)?;
    inspect_mp3(&bytes).map_err(|error| match error {
        Error::Message(message) => Error::Message(format!("{}: {message}", path.display())),
        other => other,
    })
}

fn fmt_duration(seconds: f64) -> String {
    let total_ms = (seconds * 1000.0).round() as u64;
    let minutes = total_ms / 60_000;
    let secs = (total_ms % 60_000) as f64 / 1000.0;
    format!("{minutes}:{secs:06.3}")
}

/// Compares two MP3 files by decoded stream properties.
pub fn compare_mp3(left: &Path, right: &Path) -> Result<Mp3Comparison> {
    let left_info = inspect_mp3_file(left)?;
    let right_info = inspect_mp3_file(right)?;
    let mut differences = Vec::new();
    if left_info.version != right_info.version {
        differences.push(format!(
            "Version: {} ≠ {}",
            left_info.version, right_info.version
        ));
    }
    if left_info.layer != right_info.layer {
        differences.push(format!("Layer: {} ≠ {}", left_info.layer, right_info.layer));
    }
    if left_info.sample_rate != right_info.sample_rate {
        differences.push(format!(
            "Sample rate: {} Hz ≠ {} Hz",
            left_info.sample_rate, right_info.sample_rate
        ));
    }
    if left_info.channels != right_info.channels {
        differences.push(format!(
            "Channels: {} ≠ {}",
            left_info.channels, right_info.channels
        ));
    }
    if left_info.samples != right_info.samples {
        differences.push(format!(
            "Duration: {} ≠ {} ({} vs {} samples)",
            fmt_duration(left_info.duration_seconds),
            fmt_duration(right_info.duration_seconds),
            left_info.samples,
            right_info.samples
        ));
    }
    let left_avg = left_info.average_bitrate_kbps.round() as u32;
    let right_avg = right_info.average_bitrate_kbps.round() as u32;
    if left_avg != right_avg {
        differences.push(format!(
            "Average bitrate: {left_avg} kbps ≠ {right_avg} kbps"
        ));
    }
    if left_info.frames != right_info.frames {
        differences.push(format!(
            "Audio frames: {} ≠ {}",
            left_info.frames, right_info.frames
        ));
    }
    if left_info.is_vbr != right_info.is_vbr {
        differences.push(format!(
            "Bitrate mode: {} ≠ {}",
            left_info.bitrate_mode(),
            right_info.bitrate_mode()
        ));
    }
    for ((label, left_value), (_, right_value)) in left_info
        .id3
        .fields()
        .into_iter()
        .zip(right_info.id3.fields())
    {
        if left_value != right_value {
            differences.push(format!(
                "{label}: {} ≠ {}",
                left_value.unwrap_or("—"),
                right_value.unwrap_or("—")
            ));
        }
    }
    let duration_delta_seconds = left_info.duration_seconds - right_info.duration_seconds;
    Ok(Mp3Comparison {
        left: left_info,
        right: right_info,
        differences,
        duration_delta_seconds,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn frame_128_44k() -> Vec<u8> {
        // 0xFF 0xFB: MPEG-1 Layer III, no CRC; 0x90: 128 kbps, 44.1 kHz;
        // 0x00: stereo, no padding.
        let header = [0xFF, 0xFB, 0x90, 0x00];
        let length = 144 * 128_000 / 44_100; // 417 bytes
        let mut frame = vec![0_u8; length];
        frame[..4].copy_from_slice(&header);
        frame
    }

    fn synchsafe_encode(value: usize) -> [u8; 4] {
        [
            ((value >> 21) & 0x7F) as u8,
            ((value >> 14) & 0x7F) as u8,
            ((value >> 7) & 0x7F) as u8,
            (value & 0x7F) as u8,
        ]
    }

    fn id3_tag(major: u8, frames: &[(&str, &[u8])]) -> Vec<u8> {
        let mut body = Vec::new();
        for (id, payload) in frames {
            body.extend_from_slice(id.as_bytes());
            if major == 2 {
                let size = payload.len();
                body.extend_from_slice(&[
                    ((size >> 16) & 0xFF) as u8,
                    ((size >> 8) & 0xFF) as u8,
                    (size & 0xFF) as u8,
                ]);
            } else if major == 4 {
                body.extend_from_slice(&synchsafe_encode(payload.len()));
            } else {
                body.extend_from_slice(&(payload.len() as u32).to_be_bytes());
            }
            if major != 2 {
                body.extend_from_slice(&[0, 0]);
            }
            body.extend_from_slice(payload);
        }
        let mut tag = vec![b'I', b'D', b'3', major, 0, 0];
        tag.extend_from_slice(&synchsafe_encode(body.len()));
        tag.extend_from_slice(&body);
        tag
    }

    fn audio_only(frames: usize) -> Vec<u8> {
        let mut data = Vec::new();
        for _ in 0..frames {
            data.extend_from_slice(&frame_128_44k());
        }
        data
    }

    fn unique_temp_dir(suffix: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-mp3-{suffix}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_basic_cbr_stream() {
        let mut data = Vec::new();
        data.extend_from_slice(b"ID3\x03\x00\x00\x00\x00\x00\x00");
        for _ in 0..3 {
            data.extend_from_slice(&frame_128_44k());
        }
        let info = inspect_mp3(&data).unwrap();
        assert_eq!(info.version, "MPEG-1");
        assert_eq!(info.layer, "Layer III");
        assert_eq!(info.sample_rate, 44_100);
        assert_eq!(info.channels, 2);
        assert_eq!(info.bitrate_kbps, 128);
        assert_eq!(info.frames, 3);
        assert_eq!(info.samples, 3 * 1152);
        assert!(!info.is_vbr);
        assert_eq!(info.id3v2_bytes, 10);
        assert!(!info.has_id3v1);
        assert!((info.duration_seconds - 3456.0 / 44100.0).abs() < 1e-9);
        assert!(info.vbr_header.is_none());
    }

    #[test]
    fn skips_id3v1_suffix() {
        let mut data = Vec::new();
        for _ in 0..2 {
            data.extend_from_slice(&frame_128_44k());
        }
        let mut tag = vec![0_u8; 128];
        tag[..3].copy_from_slice(b"TAG");
        data.extend_from_slice(&tag);
        let info = inspect_mp3(&data).unwrap();
        assert_eq!(info.frames, 2);
        assert!(info.has_id3v1);
        assert_eq!(info.file_size, data.len());
    }

    #[test]
    fn detects_xing_header() {
        let mut frame = frame_128_44k();
        frame[36..40].copy_from_slice(b"Xing");
        frame[40..44].copy_from_slice(&1_u32.to_be_bytes()); // frames field present
        frame[44..48].copy_from_slice(&3_u32.to_be_bytes());
        let mut data = Vec::new();
        data.extend_from_slice(&frame);
        data.extend_from_slice(&frame_128_44k());
        data.extend_from_slice(&frame_128_44k());
        let info = inspect_mp3(&data).unwrap();
        assert!(info.is_vbr);
        assert_eq!(info.vbr_header.as_deref(), Some("Xing"));
        assert_eq!(info.declared_frames, Some(3));
        assert_eq!(info.frames, 3);
    }

    #[test]
    fn invalid_input_is_an_error() {
        assert!(inspect_mp3(b"not an mp3 file at all").is_err());
        assert!(inspect_mp3(&[]).is_err());
    }

    #[test]
    fn parses_id3v23_text_tags() {
        let tag = id3_tag(
            3,
            &[
                ("TIT2", b"\x00Featherweight"),
                ("TPE1", b"\x00Feather Artist"),
                ("TALB", b"\x00Light Album"),
                ("TPE2", b"\x00Various Birds"),
                ("TRCK", b"\x003/10"),
                ("TPOS", b"\x001/2"),
                ("TYER", b"\x002026"),
                ("TCON", b"\x00Synth Pop"),
                ("TCOM", b"\x00A Composer"),
            ],
        );
        let tag_len = tag.len();
        let mut data = tag;
        data.extend_from_slice(&audio_only(2));
        let info = inspect_mp3(&data).unwrap();
        assert_eq!(info.id3v2_bytes, tag_len);
        assert_eq!(info.frames, 2);
        assert_eq!(info.id3.title.as_deref(), Some("Featherweight"));
        assert_eq!(info.id3.artist.as_deref(), Some("Feather Artist"));
        assert_eq!(info.id3.album.as_deref(), Some("Light Album"));
        assert_eq!(info.id3.album_artist.as_deref(), Some("Various Birds"));
        assert_eq!(info.id3.track.as_deref(), Some("3/10"));
        assert_eq!(info.id3.disc.as_deref(), Some("1/2"));
        assert_eq!(info.id3.year.as_deref(), Some("2026"));
        assert_eq!(info.id3.genre.as_deref(), Some("Synth Pop"));
        assert_eq!(info.id3.composer.as_deref(), Some("A Composer"));
        assert_eq!(info.id3.fields()[0], ("ID3 title", Some("Featherweight")));
    }

    #[test]
    fn parses_id3v24_utf16_and_utf8_tags() {
        let title = "Fèather 羽";
        let mut title_payload = vec![1, 0xFF, 0xFE];
        for unit in title.encode_utf16() {
            title_payload.extend_from_slice(&unit.to_le_bytes());
        }
        let artist = "Artíst 🎵";
        let mut artist_payload = vec![3];
        artist_payload.extend_from_slice(artist.as_bytes());
        let tag = id3_tag(4, &[("TIT2", &title_payload), ("TPE1", &artist_payload)]);
        let mut data = tag;
        data.extend_from_slice(&audio_only(1));
        let info = inspect_mp3(&data).unwrap();
        assert_eq!(info.id3.title.as_deref(), Some(title));
        assert_eq!(info.id3.artist.as_deref(), Some(artist));
        assert_eq!(info.id3.album, None);
    }

    #[test]
    fn falls_back_to_id3v1_text_fields() {
        let mut data = audio_only(1);
        let mut tag = vec![0_u8; 128];
        tag[..3].copy_from_slice(b"TAG");
        tag[3..8].copy_from_slice(b"Title");
        tag[33..39].copy_from_slice(b"Artist");
        tag[63..68].copy_from_slice(b"Album");
        tag[93..97].copy_from_slice(b"2026");
        tag[125] = 0;
        tag[126] = 7;
        tag[127] = 17;
        data.extend_from_slice(&tag);
        let info = inspect_mp3(&data).unwrap();
        assert_eq!(info.id3.title.as_deref(), Some("Title"));
        assert_eq!(info.id3.artist.as_deref(), Some("Artist"));
        assert_eq!(info.id3.album.as_deref(), Some("Album"));
        assert_eq!(info.id3.year.as_deref(), Some("2026"));
        assert_eq!(info.id3.track.as_deref(), Some("7"));
        assert_eq!(info.id3.genre.as_deref(), Some("ID3v1 genre 17"));
        assert_eq!(info.frames, 1);
    }

    #[test]
    fn comparison_reports_id3_tag_changes() {
        let dir = unique_temp_dir("tags");
        let left_path = dir.join("left.mp3");
        let right_path = dir.join("right.mp3");
        let mut left = id3_tag(3, &[("TIT2", b"\x00Feather"), ("TPE1", b"\x00Same Artist")]);
        left.extend_from_slice(&audio_only(2));
        let mut right = id3_tag(
            3,
            &[("TIT2", b"\x00Feather 2"), ("TPE1", b"\x00Same Artist")],
        );
        right.extend_from_slice(&audio_only(2));
        std::fs::write(&left_path, &left).unwrap();
        std::fs::write(&right_path, &right).unwrap();
        let comparison = compare_mp3(&left_path, &right_path).unwrap();
        assert!(!comparison.is_identical());
        assert!(
            comparison
                .differences
                .iter()
                .any(|line| line == "ID3 title: Feather ≠ Feather 2")
        );
        assert!(
            comparison
                .differences
                .iter()
                .all(|line| !line.starts_with("ID3 artist:"))
        );
        assert!(compare_mp3(&left_path, &left_path).unwrap().is_identical());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_apic_cover_metadata_and_reports_picture_differences() {
        let mut cursor = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            3,
            2,
            image::Rgba([10, 20, 30, 255]),
        ))
        .write_to(&mut cursor, image::ImageFormat::Png)
        .unwrap();
        let png = cursor.into_inner();

        let mut apic = Vec::new();
        apic.extend_from_slice(b"\x03image/png\x00\x03front\x00");
        apic.extend_from_slice(&png);
        let mut data = id3_tag(3, &[("TIT2", b"\x00With Art"), ("APIC", &apic)]);
        data.extend_from_slice(&audio_only(1));
        let info = inspect_mp3(&data).unwrap();
        let summary = info.id3.picture.as_deref().expect("picture metadata");
        assert!(summary.contains("Front cover"), "{summary}");
        assert!(summary.contains("image/png"), "{summary}");
        assert!(summary.contains("3×2"), "{summary}");
        assert_eq!(info.id3.picture_bytes.as_deref(), Some(png.as_slice()));
        assert!(
            serde_json::to_value(&info.id3)
                .unwrap()
                .get("picture_bytes")
                .is_none(),
            "raw cover bytes must stay out of serialized reports"
        );
        assert!(
            summary.contains(&format!("{} bytes", png.len())),
            "{summary}"
        );
        assert!(summary.contains("description: front"), "{summary}");
        assert_eq!(
            info.id3
                .fields()
                .iter()
                .find(|(label, _)| *label == "ID3 picture")
                .and_then(|(_, value)| *value),
            Some(summary)
        );

        let dir = unique_temp_dir("apic");
        let left_path = dir.join("left.mp3");
        let right_path = dir.join("right.mp3");
        std::fs::write(&left_path, &data).unwrap();
        let mut other = data.clone();
        let old = b"front";
        let position = other
            .windows(old.len())
            .position(|window| window == old)
            .expect("APIC description");
        other[position..position + old.len()].copy_from_slice(b"backs");
        std::fs::write(&right_path, &other).unwrap();
        let comparison = compare_mp3(&left_path, &right_path).unwrap();
        assert!(
            comparison
                .differences
                .iter()
                .any(|line| line.starts_with("ID3 picture:")
                    && line.contains("front")
                    && line.contains("backs"))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_id3v22_pic_and_utf16_description() {
        let mut pic = Vec::new();
        pic.extend_from_slice(b"\x01JPG");
        pic.push(0x04);
        pic.extend_from_slice(&[0xFF, 0xFE, b'O', 0, b'L', 0, b'D', 0, 0, 0]);
        pic.extend_from_slice(b"not-a-real-jpeg");
        let mut data = id3_tag(2, &[("PIC", &pic)]);
        data.extend_from_slice(&audio_only(1));
        let info = inspect_mp3(&data).unwrap();
        let summary = info.id3.picture.as_deref().expect("PIC metadata");
        assert!(summary.contains("Back cover"), "{summary}");
        assert!(summary.contains("image/jpeg"), "{summary}");
        assert!(summary.contains("unknown size"), "{summary}");
        assert!(summary.contains("description: OLD"), "{summary}");
        assert_eq!(
            info.id3.picture_bytes.as_deref(),
            Some(&b"not-a-real-jpeg"[..])
        );
    }

    #[test]
    fn comparison_reports_duration_and_bitrate_changes() {
        let dir = std::env::temp_dir().join(format!(
            "fcompare-mp3-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let left_path = dir.join("left.mp3");
        let right_path = dir.join("right.mp3");
        let mut left = Vec::new();
        for _ in 0..4 {
            left.extend_from_slice(&frame_128_44k());
        }
        let mut right = Vec::new();
        for _ in 0..3 {
            right.extend_from_slice(&frame_128_44k());
        }
        std::fs::write(&left_path, &left).unwrap();
        std::fs::write(&right_path, &right).unwrap();
        let comparison = compare_mp3(&left_path, &right_path).unwrap();
        assert!(!comparison.is_identical());
        assert!(
            comparison
                .differences
                .iter()
                .any(|line| line.starts_with("Duration:"))
        );
        assert!(comparison.duration_delta_seconds > 0.0);
        let same = compare_mp3(&left_path, &left_path).unwrap();
        assert!(same.is_identical());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
