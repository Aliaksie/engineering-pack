// Office Open XML packages use ZIP. Stored entries keep the writer dependency-free.
fn u16le(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}
fn u32le(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}
fn crc32(bytes: &[u8]) -> u32 {
    let mut value = u32::MAX;
    for byte in bytes {
        value ^= u32::from(*byte);
        for _ in 0..8 {
            value = (value >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(value & 1));
        }
    }
    !value
}
fn size(n: usize) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| "presentation exceeds ZIP size limit".to_owned())
}
pub(super) fn archive(parts: Vec<(String, Vec<u8>)>) -> Result<Vec<u8>, String> {
    let count = u16::try_from(parts.len()).map_err(|_| "too many presentation parts")?;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in parts {
        let offset = size(out.len())?;
        let length = size(data.len())?;
        let name_len = u16::try_from(name.len()).map_err(|_| "part name too long")?;
        let crc = crc32(&data);
        u32le(&mut out, 0x04034b50);
        u32le(&mut central, 0x02014b50);
        u16le(&mut central, 20);
        for header in [&mut out, &mut central] {
            for field in [20, 0, 0, 0, 33] {
                u16le(header, field);
            }
            for field in [crc, length, length] {
                u32le(header, field);
            }
            u16le(header, name_len);
            u16le(header, 0);
        }
        central.extend([0; 10]);
        u32le(&mut central, offset);
        central.extend(name.bytes());
        out.extend(name.bytes());
        out.extend(data);
    }
    let start = size(out.len())?;
    let length = size(central.len())?;
    out.extend(central);
    u32le(&mut out, 0x06054b50);
    out.extend([0; 4]);
    u16le(&mut out, count);
    u16le(&mut out, count);
    u32le(&mut out, length);
    u32le(&mut out, start);
    u16le(&mut out, 0);
    Ok(out)
}
