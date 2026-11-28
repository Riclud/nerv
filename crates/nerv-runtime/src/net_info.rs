//! Node's `os.networkInterfaces()`: every address of every interface, by getifaddrs, with
//! the MAC address Linux keeps in /sys.

use std::collections::BTreeMap;
use std::ffi::CStr;
use std::net::{Ipv4Addr, Ipv6Addr};

use nerv_engine::{OpError, Value};

struct Address {
    address: String,
    netmask: String,
    family: &'static str,
    prefix: u32,
    scope: Option<u32>,
    internal: bool,
}

/// `{ name: [{ address, netmask, family, mac, internal, cidr, scopeid? }] }`, in the
/// order the system lists them.
pub fn network_interfaces() -> Result<Value, OpError> {
    let mut found: Vec<(String, Address)> = Vec::new();
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();

    // SAFETY: getifaddrs fills the list, which is walked read-only and freed once.
    unsafe {
        if libc::getifaddrs(&mut list) != 0 {
            return Err(crate::ops::io_error(
                std::io::Error::last_os_error(),
                "list",
                "the network interfaces",
            ));
        }

        let mut entry = list;

        while !entry.is_null() {
            let item = &*entry;

            entry = item.ifa_next;

            // As libuv does for Node: only interfaces that are up and running.
            let live = libc::IFF_UP as u32 | libc::IFF_RUNNING as u32;

            if item.ifa_addr.is_null()
                || item.ifa_netmask.is_null()
                || item.ifa_flags & live != live
            {
                continue;
            }

            let name = CStr::from_ptr(item.ifa_name).to_string_lossy().into_owned();
            let internal = item.ifa_flags & libc::IFF_LOOPBACK as u32 != 0;

            if let Some(address) = address_of(item.ifa_addr, item.ifa_netmask, internal) {
                found.push((name, address));
            }
        }

        libc::freeifaddrs(list);
    }

    let mut order: Vec<String> = Vec::new();
    let mut by_name: BTreeMap<String, Vec<Value>> = BTreeMap::new();

    for (name, address) in found {
        if !by_name.contains_key(&name) {
            order.push(name.clone());
        }

        let mac = mac_of(&name);
        let mut fields = vec![
            ("address".into(), Value::String(address.address.clone())),
            ("netmask".into(), Value::String(address.netmask)),
            ("family".into(), Value::String(address.family.into())),
            ("mac".into(), Value::String(mac)),
            ("internal".into(), Value::Bool(address.internal)),
            (
                "cidr".into(),
                Value::String(format!("{}/{}", address.address, address.prefix)),
            ),
        ];

        if let Some(scope) = address.scope {
            fields.push(("scopeid".into(), Value::Number(f64::from(scope))));
        }

        by_name.entry(name).or_default().push(Value::Object(fields));
    }

    let interfaces = order
        .into_iter()
        .map(|name| {
            let addresses = by_name.remove(&name).unwrap_or_default();

            (name, Value::Array(addresses))
        })
        .collect();

    Ok(Value::Object(interfaces))
}

/// SAFETY: both pointers are socket addresses of the same family, from getifaddrs.
unsafe fn address_of(
    address: *const libc::sockaddr,
    mask: *const libc::sockaddr,
    internal: bool,
) -> Option<Address> {
    unsafe {
        match i32::from((*address).sa_family) {
            libc::AF_INET => {
                let ip = Ipv4Addr::from(u32::from_be(
                    (*address.cast::<libc::sockaddr_in>()).sin_addr.s_addr,
                ));
                let netmask = Ipv4Addr::from(u32::from_be(
                    (*mask.cast::<libc::sockaddr_in>()).sin_addr.s_addr,
                ));

                Some(Address {
                    address: ip.to_string(),
                    netmask: netmask.to_string(),
                    family: "IPv4",
                    prefix: u32::from(netmask).count_ones(),
                    scope: None,
                    internal,
                })
            }
            libc::AF_INET6 => {
                let full = &*address.cast::<libc::sockaddr_in6>();
                let ip = Ipv6Addr::from(full.sin6_addr.s6_addr);
                let netmask =
                    Ipv6Addr::from((*mask.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr);

                Some(Address {
                    address: ip.to_string(),
                    netmask: netmask.to_string(),
                    family: "IPv6",
                    prefix: u128::from(netmask).count_ones(),
                    scope: Some(full.sin6_scope_id),
                    internal,
                })
            }
            _ => None,
        }
    }
}

// Linux keeps it in /sys; an interface without one (a tunnel) shows zeros, as in Node.
fn mac_of(name: &str) -> String {
    let mac = std::fs::read_to_string(format!("/sys/class/net/{name}/address")).unwrap_or_default();
    let mac = mac.trim();

    if mac.is_empty() {
        return "00:00:00:00:00:00".to_string();
    }

    mac.to_string()
}
