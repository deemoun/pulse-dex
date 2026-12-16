// SPDX-License-Identifier: GPL-3.0-only
//! The typed parser validates the table first. Locate the selected value in
//! the original chunks so all unrelated resources retain their binary layout.
use super::{ResourceId, Result, invalid};
use std::ops::Range;

fn word(d: &[u8], p: usize) -> Result<usize> {
    let s = d
        .get(p..p + 4)
        .ok_or_else(|| invalid("Truncated ARSC word"))?;
    Ok(u32::from_le_bytes(s.try_into().unwrap()) as usize)
}
fn short(d: &[u8], p: usize) -> Result<usize> {
    let s = d
        .get(p..p + 2)
        .ok_or_else(|| invalid("Truncated ARSC halfword"))?;
    Ok(u16::from_le_bytes(s.try_into().unwrap()) as usize)
}
fn put(d: &mut [u8], p: usize, n: usize) -> Result<()> {
    let n = u32::try_from(n).map_err(invalid)?;
    d.get_mut(p..p + 4)
        .ok_or_else(|| invalid("Invalid ARSC write offset"))?
        .copy_from_slice(&n.to_le_bytes());
    Ok(())
}
fn children(d: &[u8], ty: usize) -> Result<Vec<Range<usize>>> {
    let end = word(d, 4)?;
    let mut pos = short(d, 2)?;
    if end != d.len() || pos < 8 || pos > end {
        return Err(invalid("Invalid ARSC container"));
    }
    let mut result = Vec::new();
    while pos < end {
        let size = word(d, pos + 4)?;
        if size < 8 || size > end - pos {
            return Err(invalid("Invalid ARSC chunk length"));
        }
        if short(d, pos)? == ty {
            result.push(pos..pos + size)
        }
        pos += size;
    }
    Ok(result)
}

// Locate the 32-bit string index in a dense, sparse or offset16 type chunk.
fn value_offset(d: &[u8], target: usize) -> Result<usize> {
    let header = short(d, 2)?;
    let flags = short(d, 8)? >> 8;
    let count = word(d, 12)?;
    let start = word(d, 16)?;
    let slot = |i: usize| -> Result<(usize, usize)> {
        if flags & 1 != 0 {
            Ok((short(d, header + i * 4)?, short(d, header + i * 4 + 2)? * 4))
        } else if flags & 2 != 0 {
            let v = short(d, header + i * 2)?;
            Ok((i, if v == 0xffff { usize::MAX } else { v * 4 }))
        } else {
            Ok((i, word(d, header + i * 4)?))
        }
    };
    let mut offset = None;
    for i in 0..count {
        let (index, p) = slot(i)?;
        if index == target {
            offset = Some(p);
            break;
        }
    }
    let offset = offset
        .filter(|&p| p < d.len())
        .ok_or_else(|| invalid("Missing string slot"))?;
    for i in 0..count {
        let (index, p) = slot(i)?;
        if index != target && p == offset {
            return Err(invalid("Shared physical resource entry"));
        }
    }
    let entry = start + offset;
    let flags = short(d, entry + 2)?;
    let data = if flags & 8 != 0 {
        entry + 4
    } else {
        entry + short(d, entry)? + 4
    };
    if flags & 1 != 0 || d.get(data - 1) != Some(&3) {
        return Err(invalid("Expected a simple string entry"));
    }
    Ok(data)
}

fn locate(d: &[u8], id: ResourceId, mut ordinal: usize) -> Result<usize> {
    for package in children(d, 0x200)? {
        let pkg = &d[package.clone()];
        if word(pkg, 8)? != usize::from(id.package()) {
            continue;
        }
        let base = if short(pkg, 2)? >= 288 {
            word(pkg, 284)?
        } else {
            0
        };
        for ty in children(pkg, 0x201)? {
            if base + (short(&pkg[ty.clone()], 8)? & 0xff) != usize::from(id.type_id()) {
                continue;
            }
            if ordinal == 0 {
                return Ok(package.start
                    + ty.start
                    + value_offset(&pkg[ty], usize::from(id.entry()))?);
            }
            ordinal -= 1;
        }
    }
    Err(invalid("Missing ARSC type chunk"))
}

fn encode(text: &str, utf8: bool) -> Result<Vec<u8>> {
    let units = text.encode_utf16().count();
    let mut out = Vec::new();
    if utf8 {
        for len in [units, text.len()] {
            if len > 0x7fff {
                return Err(invalid("UTF-8 resource exceeds 32767 bytes"));
            }
            if len >= 128 {
                out.push(0x80 | (len >> 8) as u8)
            }
            out.push(len as u8);
        }
        out.extend_from_slice(text.as_bytes());
        out.push(0);
    } else {
        if units > 0x7fff_ffff {
            return Err(invalid("UTF-16 resource too long"));
        }
        if units >= 0x8000 {
            out.extend_from_slice(&(0x8000 | (units >> 16) as u16).to_le_bytes())
        }
        out.extend_from_slice(&(units as u16).to_le_bytes());
        for unit in text.encode_utf16().chain([0]) {
            out.extend_from_slice(&unit.to_le_bytes())
        }
    }
    out.resize(out.len().next_multiple_of(4), 0);
    Ok(out)
}

pub(super) fn replace(d: &[u8], id: ResourceId, ordinal: usize, text: &str) -> Result<Vec<u8>> {
    let target = locate(d, id, ordinal)?;
    let pools = children(d, 1)?;
    let [pool] = pools.as_slice() else {
        return Err(invalid("Expected one global string pool"));
    };
    let p = &d[pool.clone()];
    let count = word(p, 8)?;
    let styles = word(p, 12)?;
    let flags = word(p, 16)?;
    let start = word(p, 20)?;
    let style_start = word(p, 24)?;
    let end = if style_start == 0 {
        p.len()
    } else {
        style_start
    };
    let offsets = short(p, 2)? + 4 * count;
    if target < pool.end
        || offsets + 4 * styles > start
        || start > end
        || end > p.len()
        || styles > count
    {
        return Err(invalid("Unsupported string pool layout"));
    }
    let old = word(d, target)?;
    if old < styles && word(p, offsets + 4 * old)? != 0xffff_ffff {
        return Err(invalid("Editing styled strings requires span remapping"));
    }
    // Append a new pool slot instead of modifying a potentially shared string.
    let extra = encode(text, flags & 0x100 != 0)?;
    let growth = 4 + extra.len();
    let mut out = Vec::with_capacity(d.len() + growth);
    out.extend_from_slice(&d[..pool.start + offsets]);
    out.extend_from_slice(&u32::try_from(end - start).map_err(invalid)?.to_le_bytes());
    out.extend_from_slice(&p[offsets..end]);
    out.extend_from_slice(&extra);
    out.extend_from_slice(&d[pool.start + end..]);
    put(&mut out, 4, d.len() + growth)?;
    put(&mut out, pool.start + 4, p.len() + growth)?;
    put(&mut out, pool.start + 8, count + 1)?;
    put(&mut out, pool.start + 16, flags & !1)?; // Appending invalidates SORTED_FLAG.
    put(&mut out, pool.start + 20, start + 4)?;
    if style_start != 0 {
        put(&mut out, pool.start + 24, style_start + growth)?
    }
    put(&mut out, target + growth, count)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn length_prefixes_count_utf16_units_and_utf8_bytes() {
        assert_eq!(
            encode("📱", true).unwrap(),
            [2, 4, 240, 159, 147, 177, 0, 0]
        );
        assert_eq!(
            encode("📱", false).unwrap(),
            [2, 0, 0x3d, 0xd8, 0xf1, 0xdc, 0, 0]
        );
        let long = "a".repeat(32768);
        assert_eq!(encode(&long, false).unwrap()[..4], [0, 128, 0, 128]);
        assert!(encode(&long, true).is_err());
    }

    #[test]
    fn offsets_for_dense_sparse_and_compact_strings() {
        for (flags, slot, index) in [(0, [0; 4], 0), (1, [42, 0, 0, 0], 42), (2, [0, 0, 0, 0], 0)] {
            let mut chunk = vec![0; 40];
            chunk[2] = 20;
            chunk[9] = flags;
            chunk[12] = 1;
            chunk[16] = 24;
            chunk[20..24].copy_from_slice(&slot);
            chunk[24] = 8;
            chunk[35] = 3;
            assert_eq!(value_offset(&chunk, index).unwrap(), 36);
            chunk[26] = 8;
            chunk[27] = 3;
            assert_eq!(value_offset(&chunk, index).unwrap(), 28);
            chunk[27] = 1;
            assert!(value_offset(&chunk, index).is_err());
        }
    }
}
