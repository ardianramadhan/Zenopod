// Kecepatan internet: byte/detik sejak pengukuran sebelumnya, dijumlah dari adaptor aktif
// (tanpa loopback, tunnel, dan adaptor virtual), seperti NetworkInterface di .NET.

use super::Out;
use serde_json::json;
use std::time::Instant;
use windows::Win32::NetworkManagement::IpHelper::{
    GetAdaptersAddresses, GetIfEntry2, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST, GAA_FLAG_SKIP_UNICAST,
    IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::AF_UNSPEC;

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_TYPE_TUNNEL: u32 = 131;
const VIRTUAL: [&str; 8] = ["virtual", "hyper-v", "vethernet", "vmware", "virtualbox", "pseudo", "loopback", "wsl"];

#[derive(Default)]
pub struct Net {
    last: Option<(u64, u64, Instant)>,
}

fn totals() -> (u64, u64) {
    let (mut down, mut up) = (0u64, 0u64);
    let flags = GAA_FLAG_SKIP_UNICAST | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024u32;
    let mut buf: Vec<u64> = Vec::new();
    unsafe {
        for _ in 0..3 {
            buf = vec![0u64; size as usize / 8 + 1];
            let ret = GetAdaptersAddresses(AF_UNSPEC.0 as u32, flags, None, Some(buf.as_mut_ptr().cast()), &mut size);
            if ret == 0 {
                break;
            }
            if ret != 111 {
                return (0, 0); // bukan ERROR_BUFFER_OVERFLOW
            }
        }
        let mut node = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !node.is_null() {
            let a = &*node;
            node = a.Next;
            if a.OperStatus != IfOperStatusUp || a.IfType == IF_TYPE_SOFTWARE_LOOPBACK || a.IfType == IF_TYPE_TUNNEL {
                continue;
            }
            let text = format!(
                "{} {}",
                a.Description.to_string().unwrap_or_default(),
                a.FriendlyName.to_string().unwrap_or_default()
            )
            .to_lowercase();
            if VIRTUAL.iter().any(|v| text.contains(v)) {
                continue;
            }
            let mut row = MIB_IF_ROW2 { InterfaceLuid: a.Luid, ..Default::default() };
            if GetIfEntry2(&mut row).is_ok() {
                down += row.InOctets;
                up += row.OutOctets;
            }
        }
    }
    (down, up)
}

impl Net {
    pub fn emit(&mut self, out: &Out) {
        let (down, up) = totals();
        let now = Instant::now();
        let mut rate = (0u64, 0u64);
        if let Some((last_down, last_up, at)) = self.last {
            let seconds = now.duration_since(at).as_secs_f64();
            if seconds > 0.2 {
                rate = ((down.saturating_sub(last_down) as f64 / seconds) as u64, (up.saturating_sub(last_up) as f64 / seconds) as u64);
            }
        }
        self.last = Some((down, up, now));
        out.send("net", json!({ "down": rate.0, "up": rate.1 }));
    }
}
