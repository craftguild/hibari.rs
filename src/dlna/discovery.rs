mod messages;
mod socket;

#[cfg(test)]
mod tests;

use self::socket::{PORT, Packet, SsdpSocket};
use super::addresses::{Addresses, DiscoveryLink};
use crate::{
    net::{Family, InterfaceAddress},
    server::App,
};
use std::{io, time::Duration};
use tokio::{
    sync::watch,
    time::{Instant, interval, sleep},
};

const RETRY: Duration = Duration::from_secs(1);
const MAX_RETRY: Duration = Duration::from_secs(60);
const ANNOUNCE: Duration = Duration::from_secs(600);

pub async fn run(app: &App) {
    let (changes, links) = watch::channel(app.addresses.discovery_links(&app.config));
    let refresh = async {
        let mut timer = interval(Duration::from_secs(1));
        let mut failed = false;
        loop {
            timer.tick().await;
            match app.addresses.refresh() {
                Ok(()) => {
                    failed = false;
                    let selected = app.addresses.discovery_links(&app.config);
                    changes.send_if_modified(|prev| {
                        if *prev == selected {
                            return false;
                        }
                        *prev = selected;
                        true
                    });
                }
                Err(error) if !failed => {
                    failed = true;
                    crate::logging::record!(WARN, Discovery, "interfaces_unavailable", reason=%error, "Could not refresh DLNA addresses");
                }
                Err(_) => {}
            }
        }
    };
    tokio::join!(
        refresh,
        supervise(app, Family::Ipv4, links.clone()),
        supervise(app, Family::Ipv6, links),
    );
}

async fn supervise(app: &App, family: Family, mut links: watch::Receiver<Vec<DiscoveryLink>>) {
    let mut delay = RETRY;
    loop {
        let selected = selected_links(&mut links, family);
        if selected.is_empty() {
            if links.changed().await.is_err() {
                return;
            }
            delay = RETRY;
            continue;
        }
        let start = Instant::now();
        let result = match SsdpSocket::open(family, PORT) {
            Ok(socket) => listen(app, family, socket, selected, &mut links).await,
            Err(error) => Err(error),
        };
        match result {
            Ok(()) => delay = RETRY,
            Err(error) => {
                if start.elapsed() >= MAX_RETRY {
                    delay = RETRY;
                }
                crate::logging::record!(WARN, Discovery, "retrying", family=?family, reason=%error, retry_seconds=delay.as_secs(), "SSDP socket unavailable; retrying");
                tokio::select! {
                    _ = sleep(delay) => delay = (delay * 2).min(MAX_RETRY),
                    result = links.changed() => {
                        if result.is_err() {
                            return;
                        }
                        delay = RETRY;
                    }
                }
            }
        }
    }
}

fn selected_links(
    links: &mut watch::Receiver<Vec<DiscoveryLink>>,
    family: Family,
) -> Vec<DiscoveryLink> {
    links
        .borrow_and_update()
        .iter()
        .filter(|link| Family::of(link.primary.addr.ip()) == family)
        .cloned()
        .collect()
}

struct Membership {
    link: DiscoveryLink,
    joined: bool,
    next: Instant,
    retry: Duration,
}

impl Membership {
    fn new(link: DiscoveryLink) -> Self {
        Self {
            link,
            joined: false,
            next: Instant::now(),
            retry: RETRY,
        }
    }

    async fn announce(&mut self, socket: &mut SsdpSocket, uuid: &str) {
        let result = self.send(socket, uuid).await;
        match result {
            Ok(()) => {
                self.next = Instant::now() + ANNOUNCE;
                self.retry = RETRY;
            }
            Err(error) => {
                crate::logging::record!(WARN, Discovery, "interface_retrying", interface=%self.link.primary.name, address=%self.link.primary.addr, retry_seconds=self.retry.as_secs(), reason=%error, "SSDP interface unavailable; retrying");
                self.next = Instant::now() + self.retry;
                self.retry = (self.retry * 2).min(MAX_RETRY);
            }
        }
    }

    async fn send(&mut self, socket: &mut SsdpSocket, uuid: &str) -> io::Result<()> {
        if !self.joined {
            socket.join(&self.link.primary)?;
            self.joined = true;
            crate::logging::record!(INFO, Discovery, "interface_joined", interface=%self.link.primary.name, address=%self.link.primary.addr, "SSDP interface joined");
        }
        let mut result = Ok(());
        for address in self.link.advertisements() {
            if let Err(error) = messages::advertise(socket, address, uuid, true).await {
                result = Err(error);
            }
        }
        result
    }

    async fn update(
        &mut self,
        socket: &mut SsdpSocket,
        addresses: &Addresses,
        link: DiscoveryLink,
        uuid: &str,
    ) {
        if self.link == link {
            return;
        }
        if self.joined {
            for previous in self.link.advertisements().filter(|previous| {
                !link
                    .advertisements()
                    .any(|entry| entry.addr == previous.addr)
                    && addresses
                        .unicast(previous.index, previous.addr.ip())
                        .is_none()
            }) {
                let _ = messages::advertise(socket, previous, uuid, false).await;
            }
        }
        self.link = link;
        self.next = Instant::now();
        self.retry = RETRY;
    }
}

async fn reconcile(
    socket: &mut SsdpSocket,
    addresses: &Addresses,
    memberships: &mut Vec<Membership>,
    selected: Vec<DiscoveryLink>,
    uuid: &str,
) -> io::Result<()> {
    let mut existing = std::mem::take(memberships);
    // The socket and its selected links already belong to one IP family.
    for link in selected {
        let membership = match existing
            .iter()
            .position(|item| item.link.primary.index == link.primary.index)
        {
            Some(index) => {
                let mut membership = existing.swap_remove(index);
                membership.update(socket, addresses, link, uuid).await;
                membership
            }
            None => Membership::new(link),
        };
        memberships.push(membership);
    }
    for membership in existing.iter().filter(|entry| entry.joined) {
        for address in membership.link.advertisements() {
            let _ = messages::advertise(socket, address, uuid, false).await;
        }
        if let Err(error) = socket.leave(&membership.link.primary) {
            crate::logging::record!(DEBUG, Discovery, "interface_leave_failed", interface=%membership.link.primary.name, reason=%error, "Could not leave SSDP interface");
            return Err(error);
        }
        crate::logging::record!(INFO, Discovery, "interface_left", interface=%membership.link.primary.name, address=%membership.link.primary.addr, "SSDP interface left");
    }
    Ok(())
}

async fn listen(
    app: &App,
    family: Family,
    mut socket: SsdpSocket,
    selected: Vec<DiscoveryLink>,
    links: &mut watch::Receiver<Vec<DiscoveryLink>>,
) -> io::Result<()> {
    let uuid = format!("uuid:{}", app.catalog.uuid);
    let mut memberships: Vec<_> = selected.into_iter().map(Membership::new).collect();
    let mut bytes = [0; 8192];
    loop {
        let Some(next) = memberships.iter().map(|membership| membership.next).min() else {
            return Ok(());
        };
        tokio::select! {
            _ = tokio::time::sleep_until(next) => {
                for membership in memberships.iter_mut().filter(|item| item.next <= Instant::now()) {
                    membership.announce(&mut socket, &uuid).await;
                }
            }
            change = links.changed() => {
                let selected = if change.is_ok() { selected_links(links, family) } else { Vec::new() };
                reconcile(&mut socket, &app.addresses, &mut memberships, selected, &uuid).await?;
            }
            packet = socket.receive(&mut bytes) => {
                if let Some(packet) = packet?
                    && let Some(link) = incoming_link(&app.addresses, &memberships, &packet)
                {
                    messages::receive(app, &mut socket, &link, &uuid, packet.peer, &bytes[..packet.len]).await;
                }
            }
        }
    }
}

fn incoming_link(
    addresses: &Addresses,
    memberships: &[Membership],
    packet: &Packet,
) -> Option<InterfaceAddress> {
    let membership = memberships.iter().find(|item| {
        item.joined
            && item.link.primary.index == packet.interface
            && Family::of(item.link.primary.addr.ip()) == Family::of(packet.destination)
    })?;
    if packet.destination == SsdpSocket::multicast(&membership.link.primary).ip() {
        return Some(
            addresses
                .multicast_reply(packet.interface, packet.peer.ip())
                .unwrap_or_else(|| membership.link.primary.clone()),
        );
    }
    addresses.unicast(packet.interface, packet.destination)
}
