use crate::Result;
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};

#[derive(Debug, PartialEq, Serialize)]
pub struct Load {
    offset: u64,
    vaddr: u64,
    alignment: u64,
}

pub fn inspect(mut file: impl Read + Seek) -> Result<Vec<Load>> {
    let length = file.seek(SeekFrom::End(0))?;
    file.rewind()?;
    let mut header = [0; 64];
    if length < 64 {
        return Err("expected little-endian ELF64".into());
    }
    file.read_exact(&mut header)?;
    if &header[..6] != b"\x7fELF\x02\x01" {
        return Err("expected little-endian ELF64".into());
    }
    if u16::from_le_bytes(header[18..20].try_into()?) != 183 {
        return Err("expected AArch64".into());
    }
    let table = u64::from_le_bytes(header[32..40].try_into()?);
    let size = u16::from_le_bytes(header[54..56].try_into()?);
    let count = u16::from_le_bytes(header[56..58].try_into()?);
    if size != 56
        || count == 0
        || table
            .checked_add(u64::from(count) * 56)
            .is_none_or(|end| end > length)
    {
        return Err("invalid program headers".into());
    }
    file.seek(SeekFrom::Start(table))?;
    let mut loads = Vec::new();
    for _ in 0..count {
        let mut record = [0; 56];
        file.read_exact(&mut record)?;
        if u32::from_le_bytes(record[..4].try_into()?) != 1 {
            continue;
        }
        let word = |start| u64::from_le_bytes(record[start..start + 8].try_into().unwrap());
        let offset = word(8);
        let vaddr = word(16);
        let bytes = word(32);
        let alignment = word(48);
        if alignment < 16384
            || !alignment.is_power_of_two()
            || vaddr % alignment != offset % alignment
            || offset.checked_add(bytes).is_none_or(|end| end > length)
            || bytes > word(40)
        {
            return Err("incompatible PT_LOAD".into());
        }
        loads.push(Load {
            offset,
            vaddr,
            alignment,
        });
    }
    if loads.is_empty() {
        return Err("no loadable segments".into());
    }
    Ok(loads)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn fixture() -> [u8; 128] {
        let mut e = [0; 128];
        e[..6].copy_from_slice(b"\x7fELF\x02\x01");
        e[18] = 183;
        e[32] = 64;
        e[54] = 56;
        e[56] = 1;
        e[64] = 1;
        e[96] = 128;
        e[104] = 128;
        e[112..120].copy_from_slice(&16384u64.to_le_bytes());
        e
    }
    #[test]
    fn alignment_and_abi() {
        assert_eq!(
            inspect(Cursor::new(fixture())).unwrap(),
            vec![Load {
                offset: 0,
                vaddr: 0,
                alignment: 16384
            }]
        );
        for (start, value) in [
            (112, 4096u64),
            (112, 24576),
            (80, 4096),
            (72, u64::MAX),
            (32, u64::MAX),
            (104, 1),
        ] {
            let mut e = fixture();
            e[start..start + 8].copy_from_slice(&value.to_le_bytes());
            assert!(inspect(Cursor::new(e)).is_err());
        }
        for (index, value) in [(18, 62), (54, 55), (56, 0), (64, 4), (5, 2)] {
            let mut e = fixture();
            e[index] = value;
            assert!(inspect(Cursor::new(e)).is_err());
        }
        assert!(inspect(Cursor::new(&fixture()[..75])).is_err());
    }
}
