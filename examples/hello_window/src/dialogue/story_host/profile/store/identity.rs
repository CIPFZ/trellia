//! UC-86。一次性签发本地身份，不用于授权或模拟。
use rand::{TryRng, rngs::SysRng};
use std::io;

#[cfg(test)]
pub(super) type Fill = fn(&mut [u8]) -> io::Result<usize>;
pub(super) fn issue(#[cfg(test)] fill: Option<Fill>) -> io::Result<(u64, u64)> {
    #[cfg(test)]
    if let Some(fill) = fill {
        return issue_with(fill);
    }
    issue_with(|buf| {
        SysRng.try_fill_bytes(buf).map_err(io::Error::other)?;
        Ok(buf.len())
    })
}

fn issue_with(mut fill: impl FnMut(&mut [u8]) -> io::Result<usize>) -> io::Result<(u64, u64)> {
    let mut bytes = [0; 16];
    let count = fill(&mut bytes)?;
    if count < bytes.len() {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    if count != bytes.len() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let [a, b] = bytes.as_chunks::<8>().0 else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    let player = u64::from_le_bytes(*a);
    let generation = u64::from_le_bytes(*b);
    if !valid((player, generation)) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok((player, generation))
}

pub(super) fn valid((player, generation): (u64, u64)) -> bool {
    player != 0 && generation != 0 && player != generation
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::ErrorKind;

    #[test]
    fn system_pair() {
        let (p, g) = issue(None).expect("系统随机源不可用");
        assert!(p != 0 && g != 0 && p != g);
    }

    #[test]
    fn exact_bytes() {
        let mut count = 0;
        let pair = issue_with(|dst| {
            count += 1;
            dst.copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8, 8, 7, 6, 5, 4, 3, 2, 1]);
            Ok(dst.len())
        })
        .unwrap();
        assert_eq!(count, 1);
        assert_eq!(pair, (0x0807060504030201, 0x0102030405060708));
    }

    fn denied(mut fill: impl FnMut(&mut [u8]) -> io::Result<usize>, kind: ErrorKind) {
        let mut attempts = 0;
        let mut writes = 0;
        let reply = issue_with(|buf| {
            attempts += 1;
            fill(buf)
        })
        .map(|_| writes += 1);
        assert_eq!(reply.unwrap_err().kind(), kind);
        assert_eq!((attempts, writes), (1, 0));
    }

    #[test]
    fn failure_does_not_reach_writer() {
        for code in [
            ErrorKind::PermissionDenied,
            ErrorKind::Interrupted,
            ErrorKind::Other,
        ] {
            denied(
                |buf| {
                    buf[2] = 1;
                    buf[14] = 2;
                    Err(code.into())
                },
                code,
            );
        }
    }

    #[test]
    fn short_input_does_not_reach_writer() {
        for n in 0..16 {
            denied(
                |buf| {
                    for (i, b) in buf.iter_mut().take(n).enumerate() {
                        *b = (i + 1) as u8;
                    }
                    Ok(n)
                },
                ErrorKind::UnexpectedEof,
            );
        }
        denied(|buf| Ok(buf.len() + 1), ErrorKind::InvalidData);
    }

    #[test]
    fn malformed_pair_does_not_reach_writer() {
        for (a, b) in [(0u64, 0u64), (1, 0), (0, 1), (1, 1), (u64::MAX, u64::MAX)] {
            denied(
                |buf| {
                    buf[..8].copy_from_slice(&a.to_le_bytes());
                    buf[8..].copy_from_slice(&b.to_le_bytes());
                    Ok(16)
                },
                ErrorKind::InvalidData,
            );
        }
    }
}
