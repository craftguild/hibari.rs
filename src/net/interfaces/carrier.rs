use nix::libc;
use socket2::{Domain, Socket, Type};
use std::os::fd::AsRawFd;

const IFM_AVALID: libc::c_int = 1;
const IFM_ACTIVE: libc::c_int = 2;

// Darwin's net/if.h packs ifmediareq on four-byte boundaries.
#[repr(C, packed(4))]
struct IfMediaRequest {
    name: [libc::c_char; libc::IFNAMSIZ],
    current: libc::c_int,
    mask: libc::c_int,
    status: libc::c_int,
    active: libc::c_int,
    count: libc::c_int,
    modes: *mut libc::c_int,
}

// Darwin defines SIOCGIFMEDIA as _IOWR('i', 56, struct ifmediareq).
const SIOCGIFMEDIA: libc::c_ulong = 0xc000_0000
    | ((std::mem::size_of::<IfMediaRequest>() as libc::c_ulong) << 16)
    | ((b'i' as libc::c_ulong) << 8)
    | 56;

pub(super) struct Probe(Option<Socket>);

impl Probe {
    pub fn new() -> Self {
        Self(
            Socket::new(Domain::IPV6, Type::DGRAM, None)
                .or_else(|_| Socket::new(Domain::IPV4, Type::DGRAM, None))
                .ok(),
        )
    }

    pub fn active(&self, name: &str) -> bool {
        let Some(socket) = &self.0 else {
            return true;
        };
        let mut request: IfMediaRequest = unsafe { std::mem::zeroed() };
        if name.len() >= request.name.len() {
            return true;
        }
        for (dest, source) in request.name.iter_mut().zip(name.bytes()) {
            *dest = source as libc::c_char;
        }
        let result = unsafe { libc::ioctl(socket.as_raw_fd(), SIOCGIFMEDIA, &raw mut request) };
        result < 0 || request.status & IFM_AVALID == 0 || request.status & IFM_ACTIVE != 0
    }
}
