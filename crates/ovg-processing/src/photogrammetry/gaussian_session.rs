//! Bounded host-side protocol for a resident Gaussian provider.
//! Transport owns the qualified process, deadline and cancellation. Never retry
//! an ambiguous request on the same session; drop the process on any failure.
use super::ortho::Camera;
use serde::Serialize;
use std::io::{self, Read, Write};
#[derive(Debug)]
pub enum Error {
    Invalid,
    Limit,
    Protocol,
    Io(io::Error),
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    pub max_frames: u32,
    pub max_pixels: u32,
    pub tile_side: u32,
    pub max_tiles: u32,
}
impl Policy {
    pub(super) fn valid(self) -> bool {
        (1..=10000).contains(&self.max_frames)
            && (1..=4194304).contains(&self.max_pixels)
            && [256, 512, 1024].contains(&self.tile_side)
            && (1..=64).contains(&self.max_tiles)
    }
}
#[derive(Debug)]
pub struct Frame {
    pub id: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}
#[derive(Serialize)]
struct View {
    version: u32,
    width: u32,
    height: u32,
    rotation: [[f64; 3]; 3],
    center: [f64; 3],
    #[serde(rename = "K")]
    k: [[f64; 3]; 3],
}
#[derive(Serialize)]
struct Request {
    version: u32,
    id: u32,
    camera: View,
}
pub(super) fn header(r: &mut impl Read) -> Result<([u8; 4], [u32; 4]), Error> {
    let mut b = [0u8; 20];
    r.read_exact(&mut b)?;
    Ok((
        b[..4].try_into().unwrap(),
        std::array::from_fn(|i| u32::from_le_bytes(b[4 + i * 4..8 + i * 4].try_into().unwrap())),
    ))
}
pub struct Session<R, W> {
    reader: R,
    writer: W,
    p: Policy,
    next: u32,
    poisoned: bool,
}
impl<R: Read, W: Write> Session<R, W> {
    /// The caller must enforce a deadline on transport reads/writes and terminate
    /// its worker when this session is dropped or poisoned.
    pub fn open(mut reader: R, writer: W, p: Policy) -> Result<Self, Error> {
        if !p.valid() {
            return Err(Error::Invalid);
        }
        let (m, v) = header(&mut reader)?;
        if &m != b"OVGR" || v != [0; 4] {
            return Err(Error::Protocol);
        }
        Ok(Self {
            reader,
            writer,
            p,
            next: 1,
            poisoned: false,
        })
    }
    pub fn render(&mut self, c: Camera, width: u32, height: u32) -> Result<Frame, Error> {
        if self.poisoned {
            return Err(Error::Protocol);
        }
        if !c.valid() || width == 0 || height == 0 || width > 8192 || height > 8192 {
            return Err(Error::Invalid);
        }
        let pixels = u64::from(width) * u64::from(height);
        let tiles = u64::from(width.div_ceil(self.p.tile_side))
            * u64::from(height.div_ceil(self.p.tile_side));
        if self.next > self.p.max_frames
            || pixels > u64::from(self.p.max_pixels)
            || tiles > u64::from(self.p.max_tiles)
        {
            return Err(Error::Limit);
        }
        let id = self.next;
        let request = Request {
            version: 1,
            id,
            camera: View {
                version: 1,
                width,
                height,
                rotation: c.world_to_camera,
                center: c.center,
                k: [[c.fx, 0., c.cx], [0., c.fy, c.cy], [0., 0., 1.]],
            },
        };
        let mut bytes = serde_json::to_vec(&request).map_err(|_| Error::Invalid)?;
        bytes.push(b'\n');
        if bytes.len() > 4096 {
            return Err(Error::Limit);
        }
        self.poisoned = true;
        self.writer.write_all(&bytes)?;
        self.writer.flush()?;
        let (m, v) = header(&mut self.reader)?;
        let len = (pixels * 4) as u32;
        if &m != b"OVGF" || v != [id, width, height, len] {
            return Err(Error::Protocol);
        }
        let mut rgba = vec![0; len as usize];
        self.reader.read_exact(&mut rgba)?;
        self.next += 1;
        self.poisoned = false;
        Ok(Frame {
            id,
            width,
            height,
            rgba,
        })
    }
    pub fn is_poisoned(&self) -> bool {
        self.poisoned
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    fn p() -> Policy {
        Policy {
            max_frames: 2,
            max_pixels: 64,
            tile_side: 256,
            max_tiles: 1,
        }
    }
    fn camera() -> Camera {
        Camera {
            world_to_camera: [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            center: [0.; 3],
            fx: 1.,
            fy: 1.,
            cx: 0.,
            cy: 0.,
        }
    }
    fn h(b: &mut Vec<u8>, magic: &[u8; 4], v: [u32; 4]) {
        b.extend(magic);
        for x in v {
            b.extend(x.to_le_bytes());
        }
    }
    #[test]
    fn sequence_and_frame_length() {
        let mut b = vec![];
        h(&mut b, b"OVGR", [0; 4]);
        h(&mut b, b"OVGF", [1, 2, 1, 8]);
        b.extend([1; 8]);
        h(&mut b, b"OVGF", [2, 1, 1, 4]);
        b.extend([2; 4]);
        let mut s = Session::open(Cursor::new(b), Vec::new(), p()).unwrap();
        assert_eq!(s.render(camera(), 2, 1).unwrap().rgba, vec![1; 8]);
        assert_eq!(s.render(camera(), 1, 1).unwrap().id, 2);
        assert!(matches!(s.render(camera(), 1, 1), Err(Error::Limit)));
    }
    #[test]
    fn wrong_id_poisoned() {
        let mut b = vec![];
        h(&mut b, b"OVGR", [0; 4]);
        h(&mut b, b"OVGF", [2, 1, 1, 4]);
        let mut s = Session::open(Cursor::new(b), Vec::new(), p()).unwrap();
        assert!(matches!(s.render(camera(), 1, 1), Err(Error::Protocol)));
        assert!(s.is_poisoned());
    }
}
