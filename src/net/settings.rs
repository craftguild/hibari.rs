use super::interfaces::interface_index;
use crate::config::{Config, DlnaConfig, UiConfig};
use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Family {
    Ipv4,
    Ipv6,
}

impl Family {
    pub const BOTH: [Self; 2] = [Self::Ipv4, Self::Ipv6];

    pub fn of(ip: IpAddr) -> Self {
        match ip {
            IpAddr::V4(_) => Self::Ipv4,
            IpAddr::V6(_) => Self::Ipv6,
        }
    }

    pub fn loopback(self) -> SocketAddr {
        (
            match self {
                Self::Ipv4 => IpAddr::V4(Ipv4Addr::LOCALHOST),
                Self::Ipv6 => IpAddr::V6(Ipv6Addr::LOCALHOST),
            },
            0,
        )
            .into()
    }
}

#[derive(Debug)]
pub(crate) struct Bindings<'a> {
    targets: Vec<BindTarget<'a>>,
    pub optional: bool,
}

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
struct BindTarget<'a> {
    ip: IpAddr,
    interface: Option<&'a str>,
}

impl Bindings<'_> {
    pub fn addresses(&self) -> Result<Vec<SocketAddr>> {
        self.targets
            .iter()
            .map(|target| {
                if let (IpAddr::V6(ip), Some(name)) = (target.ip, target.interface) {
                    let index = interface_index(name)
                        .with_context(|| format!("unknown bind interface: {name}"))?;
                    return Ok(SocketAddrV6::new(ip, 0, 0, index).into());
                }
                Ok((target.ip, 0).into())
            })
            .collect()
    }
}

pub(crate) fn validate(config: &Config) -> Result<()> {
    dlna_bindings(&config.dlna)?;
    ui_bindings(&config.ui)?;
    if let Some(names) = &config.dlna.interfaces {
        ensure!(
            !names.is_empty()
                && names
                    .iter()
                    .all(|name| !name.trim().is_empty() && !name.contains('\0'))
                && names.iter().collect::<HashSet<_>>().len() == names.len(),
            "dlna.interfaces must contain distinct interface names"
        );
    }
    Ok(())
}

pub(crate) fn ui_bindings(config: &UiConfig) -> Result<Bindings<'_>> {
    let bindings = bindings(config.bind.as_deref(), "ui.bind")?;
    ensure!(
        bindings
            .targets
            .iter()
            .all(|target| target.ip.is_loopback()),
        "ui.bind must contain only loopback IP addresses"
    );
    Ok(bindings)
}

pub(crate) fn dlna_bindings(config: &DlnaConfig) -> Result<Bindings<'_>> {
    bindings(config.bind.as_deref(), "dlna.bind")
}

fn bindings<'a>(bind: Option<&'a [String]>, setting: &str) -> Result<Bindings<'a>> {
    let Some(bind) = bind else {
        return Ok(Bindings {
            targets: Family::BOTH
                .into_iter()
                .map(|family| BindTarget {
                    ip: family.loopback().ip(),
                    interface: None,
                })
                .collect(),
            optional: true,
        });
    };
    let targets: Vec<_> = bind
        .iter()
        .map(|value| {
            parse_bind(value).with_context(|| format!("invalid {setting} address {value:?}"))
        })
        .collect::<Result<_>>()?;
    ensure!(
        !targets.is_empty() && targets.iter().collect::<HashSet<_>>().len() == targets.len(),
        "{setting} must contain distinct IP addresses"
    );
    for target in &targets {
        ensure!(
            !target.ip.is_unspecified()
                || targets
                    .iter()
                    .filter(|other| other.ip.is_ipv6() == target.ip.is_ipv6())
                    .count()
                    == 1,
            "{setting} cannot combine a wildcard and a specific IP of the same family"
        );
    }
    Ok(Bindings {
        targets,
        optional: false,
    })
}

fn parse_bind(value: &str) -> Result<BindTarget<'_>> {
    let (address, zone) = value
        .split_once('%')
        .map_or((value, None), |(address, zone)| (address, Some(zone)));
    let ip: IpAddr = address.parse()?;
    ensure!(
        !ip.is_multicast(),
        "bind requires a unicast or wildcard IP: {value}"
    );
    match ip {
        IpAddr::V6(ip) if ip.is_unicast_link_local() => {
            ensure!(
                zone.is_some_and(|name| !name.trim().is_empty() && !name.contains(['\0', '%'])),
                "link-local bind address requires an interface name: {value}"
            );
        }
        IpAddr::V6(ip) if ip.to_ipv4_mapped().is_some() => {
            anyhow::bail!("use a native IPv4 bind address: {value}")
        }
        IpAddr::V4(ip) if ip.is_broadcast() => anyhow::bail!("invalid bind address: {value}"),
        _ => {
            ensure!(
                zone.is_none(),
                "an interface is only allowed on a link-local bind address: {value}"
            );
        }
    }
    Ok(BindTarget {
        ip,
        interface: zone,
    })
}
