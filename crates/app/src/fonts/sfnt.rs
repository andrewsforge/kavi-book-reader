//! Materialize one collection member, never face zero by accident.

fn u16_at(data: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        data.get(offset..offset.checked_add(2)?)?.try_into().ok()?,
    ))
}
fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_be_bytes(
        data.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

fn sum(data: &[u8]) -> u32 {
    data.chunks(4).fold(0u32, |sum, chunk| {
        let mut word = [0; 4];
        word[..chunk.len()].copy_from_slice(chunk);
        sum.wrapping_add(u32::from_be_bytes(word))
    })
}

pub(super) fn extract(data: Vec<u8>, index: u32) -> Option<Vec<u8>> {
    if !data.starts_with(b"ttcf") {
        return (index == 0).then_some(data);
    }
    let count = u32_at(&data, 8)?;
    if index >= count {
        return None;
    }
    let offset = usize::try_from(u32_at(
        &data,
        12usize.checked_add(usize::try_from(index).ok()?.checked_mul(4)?)?,
    )?)
    .ok()?;
    let tables = usize::from(u16_at(&data, offset.checked_add(4)?)?);
    if tables == 0 || tables > 256 {
        return None;
    }
    let header_end = offset
        .checked_add(12)?
        .checked_add(tables.checked_mul(16)?)?;
    let mut out = data.get(offset..header_end)?.to_vec();
    let mut head = None;
    for table in 0..tables {
        let record = 12 + table * 16;
        let start = usize::try_from(u32_at(&out, record + 8)?).ok()?;
        let length = usize::try_from(u32_at(&out, record + 12)?).ok()?;
        if out.len().checked_add(length)?.checked_add(3)? > super::assets::MAX_FONT_BYTES {
            return None;
        }
        let payload = data.get(start..start.checked_add(length)?)?;
        let target = u32::try_from(out.len()).ok()?;
        out[record + 8..record + 12].copy_from_slice(&target.to_be_bytes());
        if out.get(record..record + 4)? == b"head" {
            if length < 12 {
                return None;
            }
            head = Some(out.len());
        }
        out.extend_from_slice(payload);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        if out.len() > super::assets::MAX_FONT_BYTES {
            return None;
        }
    }
    if let Some(head) = head {
        out.get_mut(head + 8..head + 12)?.fill(0);
        let adjustment = 0xB1B0_AFBAu32.wrapping_sub(sum(&out));
        out[head + 8..head + 12].copy_from_slice(&adjustment.to_be_bytes());
    }
    Some(out)
}
