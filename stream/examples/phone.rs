//! A pretend phone, to try the receiver without one:
//! cargo run --example phone -- 127.0.0.1 CODE seconds first.h264 [second.h264 …]
//! Each file is WIDTHxHEIGHT=path; they alternate every 3 seconds, like a rotation.
use major_stream::*;
use std::io::{Read, Result};
use std::time::{Duration, Instant};

/// Annex B into access units: (bytes, flags).
fn units(data: &[u8]) -> Vec<(Vec<u8>, i32)> {
    let starts: Vec<usize> = (0..data.len() - 3).filter(|&i| data[i..].starts_with(&[0, 0, 1])).collect();
    let (mut out, mut unit, mut key, mut has_picture) = (vec![], vec![], false, false);
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(data.len());
        let kind = data[start + 3] & 31;
        let picture = kind == 1 || kind == 5;
        if has_picture && (!picture || data[start + 4] & 0x80 != 0) {
            out.push((std::mem::take(&mut unit), if key { FLAG_KEYFRAME } else { 0 }));
            (key, has_picture) = (false, false);
        }
        unit.push(0);
        unit.extend(&data[start..end]);
        key |= kind == 5;
        has_picture |= picture;
    }
    out.push((unit, if key { FLAG_KEYFRAME } else { 0 }));
    out
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let paired = sender::pair(&args[0], DEFAULT_PORT, &args[1], "Telefono finto")?;
    println!("paired with {}", paired.pc_name);
    let mut link = sender::resume(&args[0], DEFAULT_PORT, &paired.pin, &paired.token, "Telefono finto")?;
    println!("resumed");
    let files: Vec<_> = args[3..]
        .iter()
        .map(|arg| {
            let (size, path) = arg.split_once('=').unwrap();
            let (width, height) = size.split_once('x').unwrap();
            (width.parse::<i32>().unwrap(), height.parse::<i32>().unwrap(), units(&std::fs::read(path).unwrap()))
        })
        .collect();
    let (begin, seconds) = (Instant::now(), args[2].parse().unwrap());
    let mut sent = 0u32;
    for (width, height, units) in files.iter().cycle() {
        if begin.elapsed() >= Duration::from_secs(seconds) {
            break;
        }
        link.sock.extend(Duration::from_secs(5));
        write_message(&mut link, &[&[CONFIGURE], &width.to_be_bytes(), &height.to_be_bytes(), &60i32.to_be_bytes()])?;
        for (unit, flags) in units.iter().cycle().take(180) {
            let time = begin.elapsed().as_micros() as i64;
            link.sock.extend(Duration::from_secs(5));
            write_message(&mut link, &[&[VIDEO], &time.to_be_bytes(), &flags.to_be_bytes(), unit])?;
            sent += 1;
            std::thread::sleep(Duration::from_micros(16_600));
        }
    }
    write_message(&mut link, &[&[PING]])?;
    let mut pong = [0; 5];
    link.read_exact(&mut pong)?;
    println!("sent {sent} frames in {:.1} s, pong {pong:?}", begin.elapsed().as_secs_f32());
    write_message(&mut link, &[&[STOP]])
}
