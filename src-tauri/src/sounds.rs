//! Short, soft start/stop chimes synthesized at startup and played from memory.

use std::sync::OnceLock;

use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

static START: OnceLock<Vec<u8>> = OnceLock::new();
static STOP: OnceLock<Vec<u8>> = OnceLock::new();

const RATE: u32 = 44_100;

/// Two overlapping sine notes with a fast attack and an exponential tail.
fn chime(notes: &[(f32, f32)], volume: f32) -> Vec<u8> {
    let note_len = (RATE as f32 * 0.11) as usize;
    let step = (RATE as f32 * 0.055) as usize;
    let total = step * (notes.len() - 1) + note_len;
    let mut mix = vec![0f32; total];
    for (i, &(freq, gain)) in notes.iter().enumerate() {
        let offset = i * step;
        for n in 0..note_len {
            let t = n as f32 / RATE as f32;
            let attack = (n as f32 / (RATE as f32 * 0.004)).min(1.0);
            let decay = (-t * 28.0).exp();
            let tone = (2.0 * std::f32::consts::PI * freq * t).sin()
                + 0.25 * (4.0 * std::f32::consts::PI * freq * t).sin();
            mix[offset + n] += tone * attack * decay * gain * volume;
        }
    }
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::new(&mut cursor, spec).expect("wav writer");
        for s in mix {
            let _ = w.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16);
        }
        let _ = w.finalize();
    }
    cursor.into_inner()
}

fn play(data: &'static [u8]) {
    unsafe {
        PlaySoundW(data.as_ptr() as *const u16, std::ptr::null_mut(), SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

pub fn start() {
    play(START.get_or_init(|| chime(&[(659.3, 0.8), (987.8, 1.0)], 0.16)));
}

pub fn stop() {
    play(STOP.get_or_init(|| chime(&[(987.8, 0.9), (659.3, 0.8)], 0.13)));
}
