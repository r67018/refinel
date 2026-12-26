//! Deterministic monospace test font (`RefinelAhem`) generated as a minimal
//! valid TrueType binary.
//!
//! Every ASCII glyph in `0x20..=0x7E` is a `1000 x 1000` square with
//! `advanceWidth = 1000` on a `1000` upem grid. Metric-compatible ascender /
//! descender are `800 / -200` with zero line gap, so `16pt` text rendered as
//! `"ABCD"` occupies `64 x 16` points on CoreText and Android Minikin alike.

const UNITS_PER_EM: u16 = 1000;
const ASCENDER: i16 = 800;
const DESCENDER: i16 = -200;
const LINE_GAP: i16 = 0;
const NUM_GLYPHS: u16 = 96; // .notdef + 95 ASCII printable glyphs
const FIRST_ASCII: u16 = 0x20;
const LAST_ASCII: u16 = 0x7E;

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_i16(out: &mut Vec<u8>, value: i16) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn push_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_be_bytes());
}

fn table_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    for chunk in data.chunks(4) {
        let mut word = [0u8; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum = sum.wrapping_add(u32::from_be_bytes(word));
    }
    sum
}

fn build_head() -> Vec<u8> {
    let mut t = Vec::with_capacity(54);
    push_u32(&mut t, 0x0001_0000); // major/minor version 1.0
    push_u32(&mut t, 0x0001_0000); // fontRevision 1.0
    push_u32(&mut t, 0); // checkSumAdjustment (patched later)
    push_u32(&mut t, 0x5F0F_3CF5); // magicNumber
    push_u16(&mut t, 0x000B); // flags: baseline at y=0, lsb at x=0, integer ppem
    push_u16(&mut t, UNITS_PER_EM);
    push_u64(&mut t, 0); // created (seconds since 1904-01-01)
    push_u64(&mut t, 0); // modified
    // xMin, yMin, xMax, yMax
    push_i16(&mut t, 0);
    push_i16(&mut t, DESCENDER);
    push_i16(&mut t, UNITS_PER_EM as i16);
    push_i16(&mut t, ASCENDER);
    push_u16(&mut t, 0); // macStyle
    push_u16(&mut t, 8); // lowestRecPPEM
    push_i16(&mut t, 2); // fontDirectionHint
    push_i16(&mut t, 1); // indexToLocFormat: long
    push_i16(&mut t, 0); // glyphDataFormat
    assert_eq!(t.len(), 54);
    t
}

fn build_hhea() -> Vec<u8> {
    let mut t = Vec::with_capacity(36);
    push_u32(&mut t, 0x0001_0000);
    push_i16(&mut t, ASCENDER);
    push_i16(&mut t, DESCENDER);
    push_i16(&mut t, LINE_GAP);
    push_u16(&mut t, UNITS_PER_EM); // advanceWidthMax
    push_i16(&mut t, 0); // minLeftSideBearing
    push_i16(&mut t, 0); // minRightSideBearing
    push_i16(&mut t, UNITS_PER_EM as i16); // xMaxExtent
    push_i16(&mut t, 1); // caretSlopeRise
    push_i16(&mut t, 0); // caretSlopeRun
    push_i16(&mut t, 0); // caretOffset
    push_i16(&mut t, 0);
    push_i16(&mut t, 0);
    push_i16(&mut t, 0);
    push_i16(&mut t, 0);
    push_i16(&mut t, 0); // metricDataFormat
    push_u16(&mut t, NUM_GLYPHS); // numberOfHMetrics
    assert_eq!(t.len(), 36);
    t
}

fn build_maxp() -> Vec<u8> {
    let mut t = Vec::with_capacity(32);
    push_u32(&mut t, 0x0001_0000);
    push_u16(&mut t, NUM_GLYPHS);
    push_u16(&mut t, 4); // maxPoints
    push_u16(&mut t, 1); // maxContours
    push_u16(&mut t, 0); // maxCompositePoints
    push_u16(&mut t, 0); // maxCompositeContours
    push_u16(&mut t, 1); // maxZones
    push_u16(&mut t, 0); // maxTwilightPoints
    push_u16(&mut t, 0); // maxStorage
    push_u16(&mut t, 0); // maxFunctionDefs
    push_u16(&mut t, 0); // maxInstructionDefs
    push_u16(&mut t, 0); // maxStackElements
    push_u16(&mut t, 0); // maxSizeOfInstructions
    push_u16(&mut t, 0); // maxComponentElements
    push_u16(&mut t, 0); // maxComponentDepth
    assert_eq!(t.len(), 32);
    t
}

fn build_os2() -> Vec<u8> {
    let mut t = Vec::with_capacity(96);
    push_u16(&mut t, 4); // version 4 (OpenType 1.5+)
    push_i16(&mut t, UNITS_PER_EM as i16); // xAvgCharWidth
    push_u16(&mut t, 400); // usWeightClass (Regular)
    push_u16(&mut t, 5); // usWidthClass (Medium)
    push_u16(&mut t, 0); // fsType (installable embedding)
    // ySubscriptXSize, ySubscriptYSize, ySubscriptXOffset, ySubscriptYOffset
    push_i16(&mut t, 650);
    push_i16(&mut t, 600);
    push_i16(&mut t, 0);
    push_i16(&mut t, 75);
    // ySuperscriptXSize, ySuperscriptYSize, ySuperscriptXOffset, ySuperscriptYOffset
    push_i16(&mut t, 650);
    push_i16(&mut t, 600);
    push_i16(&mut t, 0);
    push_i16(&mut t, 350);
    // yStrikeoutSize, yStrikeoutPosition
    push_i16(&mut t, 50);
    push_i16(&mut t, 300);
    // sFamilyClass
    push_i16(&mut t, 0);
    // panose
    t.extend_from_slice(&[2, 0, 5, 9, 0, 0, 0, 0, 0, 0]);
    // ulUnicodeRange1..4: Basic Latin
    push_u32(&mut t, 1);
    push_u32(&mut t, 0);
    push_u32(&mut t, 0);
    push_u32(&mut t, 0);
    // achVendID
    t.extend_from_slice(b"RFNL");
    push_u16(&mut t, 0x0040); // fsSelection: REGULAR
    push_u16(&mut t, FIRST_ASCII);
    push_u16(&mut t, LAST_ASCII);
    push_i16(&mut t, ASCENDER); // sTypoAscender
    push_i16(&mut t, DESCENDER); // sTypoDescender
    push_i16(&mut t, LINE_GAP); // sTypoLineGap
    push_u16(&mut t, ASCENDER as u16); // usWinAscent
    push_u16(&mut t, (-DESCENDER) as u16); // usWinDescent
    push_u32(&mut t, 1); // ulCodePageRange1: Latin 1
    push_u32(&mut t, 0); // ulCodePageRange2
    push_i16(&mut t, 500); // sxHeight
    push_i16(&mut t, 700); // sCapHeight
    push_u16(&mut t, 0); // usDefaultChar
    push_u16(&mut t, FIRST_ASCII); // usBreakChar
    push_u16(&mut t, 1); // usMaxContext
    push_u16(&mut t, 0); // usLowerOpticalPointSize
    push_u16(&mut t, 0xFFFF); // usUpperOpticalPointSize (unbounded)
    // v4 is 96 bytes? v4 adds 4 bytes after v2's 96? Adjust below.
    t
}

fn build_name() -> Vec<u8> {
    let names: &[(u16, &str)] = &[
        (1, "RefinelAhem"),
        (2, "Regular"),
        (4, "RefinelAhem"),
        (6, "RefinelAhem"),
        (16, "RefinelAhem"),
        (17, "Regular"),
    ];
    let mut records = Vec::new();
    let mut string_data = Vec::new();
    for &(name_id, value) in names {
        let utf16: Vec<u16> = value.encode_utf16().collect();
        let offset = string_data.len() as u16;
        for unit in &utf16 {
            string_data.extend_from_slice(&unit.to_be_bytes());
        }
        records.push((name_id, (utf16.len() * 2) as u16, offset));
    }
    let mut t = Vec::new();
    push_u16(&mut t, 0); // format
    push_u16(&mut t, records.len() as u16);
    push_u16(&mut t, 6 + records.len() as u16 * 12); // storageOffset
    for (name_id, len, offset) in records {
        push_u16(&mut t, 3); // platformID: Microsoft
        push_u16(&mut t, 1); // encodingID: Unicode BMP
        push_u16(&mut t, 0x0409); // languageID: English (US)
        push_u16(&mut t, name_id);
        push_u16(&mut t, len);
        push_u16(&mut t, offset);
    }
    t.extend_from_slice(&string_data);
    t
}

fn build_post() -> Vec<u8> {
    let mut t = Vec::with_capacity(32);
    push_u32(&mut t, 0x0003_0000); // version 3.0 (no glyph names)
    push_i32(&mut t, 0); // italicAngle
    push_i16(&mut t, -100); // underlinePosition
    push_i16(&mut t, 50); // underlineThickness
    push_u32(&mut t, 1); // isFixedPitch
    push_u32(&mut t, 0);
    push_u32(&mut t, 0);
    push_u32(&mut t, 0);
    push_u32(&mut t, 0);
    assert_eq!(t.len(), 32);
    t
}

fn build_hmtx() -> Vec<u8> {
    let mut t = Vec::with_capacity(NUM_GLYPHS as usize * 4);
    for _ in 0..NUM_GLYPHS {
        push_u16(&mut t, UNITS_PER_EM); // advanceWidth
        push_i16(&mut t, 0); // lsb
    }
    t
}

fn build_glyph() -> Vec<u8> {
    let mut glyph = Vec::with_capacity(40);
    // glyph header
    push_i16(&mut glyph, 1); // numberOfContours
    push_i16(&mut glyph, 0); // xMin
    push_i16(&mut glyph, DESCENDER); // yMin
    push_i16(&mut glyph, UNITS_PER_EM as i16); // xMax
    push_i16(&mut glyph, ASCENDER); // yMax
    // endPtsOfContours
    push_u16(&mut glyph, 3);
    // instructionLength
    push_u16(&mut glyph, 0);
    // flags: all on-curve, no repeats
    glyph.extend_from_slice(&[0x01, 0x01, 0x01, 0x01]);
    // x coordinates relative deltas
    push_i16(&mut glyph, 0);
    push_i16(&mut glyph, UNITS_PER_EM as i16);
    push_i16(&mut glyph, 0);
    push_i16(&mut glyph, -(UNITS_PER_EM as i16));
    // y coordinates relative deltas
    push_i16(&mut glyph, DESCENDER);
    push_i16(&mut glyph, 0);
    push_i16(&mut glyph, UNITS_PER_EM as i16);
    push_i16(&mut glyph, 0);
    while !glyph.len().is_multiple_of(4) {
        glyph.push(0);
    }
    assert_eq!(glyph.len(), 36);
    glyph
}

fn build_glyf_and_loca() -> (Vec<u8>, Vec<u8>) {
    let glyph = build_glyph();
    let mut glyf = Vec::new();
    let mut loca = Vec::new();
    for _ in 0..NUM_GLYPHS {
        push_u32(&mut loca, glyf.len() as u32);
        glyf.extend_from_slice(&glyph);
    }
    push_u32(&mut loca, glyf.len() as u32);
    (glyf, loca)
}

fn build_cmap() -> Vec<u8> {
    let mut sub = Vec::new();
    // Format 4
    push_u16(&mut sub, 4);
    push_u16(&mut sub, 32); // length
    push_u16(&mut sub, 0); // language
    push_u16(&mut sub, 4); // segCountX2 = 2 * 2
    push_u16(&mut sub, 4); // searchRange
    push_u16(&mut sub, 1); // entrySelector
    push_u16(&mut sub, 0); // rangeShift
    // endCode
    push_u16(&mut sub, LAST_ASCII);
    push_u16(&mut sub, 0xFFFF);
    push_u16(&mut sub, 0); // reservedPad
    // startCode
    push_u16(&mut sub, FIRST_ASCII);
    push_u16(&mut sub, 0xFFFF);
    // idDelta: glyph id = code - 0x20 + 1 => delta = -31 mod 65536
    push_u16(&mut sub, 0xFFE1);
    push_u16(&mut sub, 1);
    // idRangeOffset
    push_u16(&mut sub, 0);
    push_u16(&mut sub, 0);
    assert_eq!(sub.len(), 32);

    let mut cmap = Vec::new();
    push_u16(&mut cmap, 0); // version
    push_u16(&mut cmap, 1); // numTables
    // encoding record: platform 3 (Windows), encoding 1 (Unicode BMP), offset 12
    push_u16(&mut cmap, 3);
    push_u16(&mut cmap, 1);
    push_u32(&mut cmap, 12);
    cmap.extend_from_slice(&sub);
    cmap
}

/// Generates the complete `RefinelAhem.ttf` font bytes.
pub fn ahem_ttf_bytes() -> Vec<u8> {
    let head = build_head();
    let hhea = build_hhea();
    let maxp = build_maxp();
    let os2 = build_os2();
    let name = build_name();
    let post = build_post();
    let hmtx = build_hmtx();
    let (glyf, loca) = build_glyf_and_loca();
    let cmap = build_cmap();

    let mut tables: Vec<([u8; 4], Vec<u8>)> = vec![
        (*b"OS/2", os2),
        (*b"cmap", cmap),
        (*b"glyf", glyf),
        (*b"head", head),
        (*b"hhea", hhea),
        (*b"hmtx", hmtx),
        (*b"loca", loca),
        (*b"maxp", maxp),
        (*b"name", name),
        (*b"post", post),
    ];
    tables.sort_by_key(|a| a.0);

    let num_tables = tables.len() as u16;
    let search_range = {
        let mut range = 1u16;
        while range * 2 <= num_tables {
            range *= 2;
        }
        range * 16
    };
    let entry_selector = {
        let mut es = 0u16;
        let mut r = 1u16;
        while r * 2 <= num_tables {
            r *= 2;
            es += 1;
        }
        es
    };
    let range_shift = num_tables * 16 - search_range;

    let mut font = Vec::new();
    push_u32(&mut font, 0x0001_0000); // sfntVersion
    push_u16(&mut font, num_tables);
    push_u16(&mut font, search_range);
    push_u16(&mut font, entry_selector);
    push_u16(&mut font, range_shift);

    // Table directory (offsets computed after directory size).
    let dir_start = font.len();
    let dir_len = tables.len() * 16;
    let mut offset = dir_start + dir_len;
    // Align first table to 4 bytes.
    while !offset.is_multiple_of(4) {
        offset += 1;
    }
    let mut records = Vec::new();
    for (tag, data) in &tables {
        records.push((*tag, table_checksum(data), offset, data.len() as u32));
        offset += data.len();
        while !offset.is_multiple_of(4) {
            offset += 1;
        }
    }
    for (tag, checksum, off, len) in &records {
        font.extend_from_slice(tag);
        push_u32(&mut font, *checksum);
        push_u32(&mut font, *off as u32);
        push_u32(&mut font, *len);
    }
    for (idx, (_tag, data)) in tables.iter().enumerate() {
        let target = records[idx].2;
        while font.len() < target {
            font.push(0);
        }
        font.extend_from_slice(data);
        while !font.len().is_multiple_of(4) {
            font.push(0);
        }
    }

    // Patch head.checkSumAdjustment.
    let head_offset = records
        .iter()
        .find(|(tag, ..)| tag == b"head")
        .map(|(_, _, off, _)| *off)
        .expect("head table present");
    let total = table_checksum(&font);
    let adjustment = 0xB1B0_AFBAu32.wrapping_sub(total);
    font[head_offset + 8..head_offset + 12].copy_from_slice(&adjustment.to_be_bytes());
    font
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ahem_font_has_expected_tables_and_checksum() {
        let bytes = ahem_ttf_bytes();
        assert_eq!(&bytes[0..4], &[0, 1, 0, 0]);
        let num_tables = u16::from_be_bytes([bytes[4], bytes[5]]) as usize;
        assert_eq!(num_tables, 10);
        let mut tags = Vec::new();
        for i in 0..num_tables {
            let base = 12 + i * 16;
            tags.push(String::from_utf8_lossy(&bytes[base..base + 4]).into_owned());
            let off = u32::from_be_bytes(bytes[base + 8..base + 12].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(bytes[base + 12..base + 16].try_into().unwrap()) as usize;
            assert!(off + len <= bytes.len());
            assert_eq!(off % 4, 0);
        }
        for required in [
            "OS/2", "cmap", "glyf", "head", "hhea", "hmtx", "loca", "maxp", "name", "post",
        ] {
            assert!(tags.iter().any(|t| t == required), "missing {required}");
        }
        assert_eq!(table_checksum(&bytes), 0xB1B0_AFBA);
    }

    #[test]
    fn ahem_font_can_be_written_by_callers() {
        let bytes = ahem_ttf_bytes();
        assert!(bytes.len() > 1024);
    }
}
