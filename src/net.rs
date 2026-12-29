//! LAN play over UDP. The host runs the only simulation; clients send controls and draw
//! snapshots. Every packet carries full state, so a lost one is simply replaced by the next.

use crate::map::{practice, wild, Gym, Kind, GYM, ROUTES};
use crate::profile::{Look, Profile, BIO_LEN, NAME_LEN};
use crate::sim::{Anchor, Controls, Mode, Player, World, DT, MAX_PLAYERS};
use serde::{Deserialize, Serialize};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const PORT: u16 = 47777;
/// "CRUX" + protocol version. Bump the last byte whenever a message or the map changes.
const HEADER: [u8; 5] = *b"CRUX\x06";
pub const MAX_LOCAL: usize = 4;
pub const TIMEOUT: Duration = Duration::from_secs(5);
const NO_HOLD: u8 = 255;
/// A limb with nothing under it.
pub const DANGLING: u8 = 254;

/// One local player: couch slot, controls and who they are.
pub type Seat = (u8, Controls, Profile);

#[derive(Serialize, Deserialize, Debug)]
enum ToServer {
    Discover,
    Input { seq: u32, players: Vec<Seat> },
    Bye,
}

#[derive(Serialize, Deserialize, Debug)]
enum ToClient {
    Info { server: u64, name: String, players: u8 },
    Snap(Snapshot),
    /// Bios by player id. Sent now and then, to keep snapshots small.
    Bios(Vec<(u8, String)>),
    /// Which map this is, with the holds of a generated route. Snapshots mean nothing without it.
    Level { map: u8, grade: u8, holds: Vec<(f32, f32, Kind)> },
    Bye,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default)]
pub struct Snapshot {
    pub tick: u32,
    /// Player id for each of the receiving client's local slots.
    pub you: [Option<u8>; MAX_LOCAL],
    pub players: Vec<View>,
    pub board: [f32; ROUTES],
}

/// What clients see of a player.
#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct View {
    pub id: u8,
    pub name: String,
    pub look: Look,
    pub mode: Mode,
    pub s: [f32; 2],
    pub h: [f32; 2],
    pub limb: [[f32; 2]; 4],
    /// Hold id under each limb; 255 = the ground, 254 = nothing.
    pub on: [u8; 4],
    pub active: Option<u8>,
    pub grip: f32,
    pub route: u8,
    pub clock: f32,
    pub attempts: [u8; ROUTES],
    pub sent: u16,
    pub flashed: u16,
    pub cheer_cd: f32,
    pub facing_right: bool,
    pub grabs: u8,
    pub misses: u8,
    pub falls: u8,
    pub tops: u8,
    pub cheers: u8,
    pub leaps: u8,
    pub chalks: u8,
    pub dabs: u8,
    /// Seconds until the chalk wears off.
    pub chalk_left: u8,
}

impl View {
    /// Guards the drawing code's array lookups against a broken or hostile host.
    fn valid(&self, g: &Gym) -> bool {
        (self.id as usize) < MAX_PLAYERS
            && (self.route as usize) < g.routes.len()
            && self.on.iter().all(|h| *h >= DANGLING || (*h as usize) < g.holds.len())
            && self.active.is_none_or(|l| l < 4)
            && self.name.len() <= NAME_LEN
            && [self.s, self.h].iter().chain(&self.limb).flatten().all(|v| v.is_finite() && v.abs() < 1000.0)
    }

    pub fn of(p: &Player) -> Self {
        View {
            id: p.id,
            name: p.profile.name.clone(),
            look: p.profile.look,
            mode: p.mode,
            s: p.s.into(),
            h: p.h.into(),
            limb: p.limb.map(Into::into),
            on: p.anchor.map(|a| match a {
                Anchor::Hold(id) => id,
                Anchor::Ground(_) => NO_HOLD,
                Anchor::Air => DANGLING,
            }),
            active: p.active.map(|l| l as u8),
            grip: p.grip,
            route: p.route as u8,
            clock: p.clock,
            attempts: p.attempts,
            sent: p.sent,
            flashed: p.flashed,
            cheer_cd: p.cheer_cd,
            facing_right: p.facing > 0.0,
            grabs: p.grabs,
            misses: p.misses,
            falls: p.falls,
            tops: p.tops,
            cheers: p.cheers,
            leaps: p.leaps,
            chalks: p.chalks,
            dabs: p.dabs,
            chalk_left: p.chalk_left.ceil() as u8,
        }
    }
}

fn encode<T: Serialize>(msg: &T) -> Vec<u8> {
    postcard::to_extend(msg, HEADER.to_vec()).expect("messages always serialize")
}

enum Decoded<T> {
    Msg(T),
    WrongVersion,
    Junk,
}

fn decode<T: for<'a> Deserialize<'a>>(data: &[u8]) -> Decoded<T> {
    if data.len() < HEADER.len() || data[..4] != HEADER[..4] {
        return Decoded::Junk;
    }
    if data[4] != HEADER[4] {
        return Decoded::WrongVersion;
    }
    postcard::from_bytes(&data[HEADER.len()..]).map_or(Decoded::Junk, Decoded::Msg)
}

fn clean_name(name: &str) -> String {
    Profile { name: name.into(), ..Default::default() }.clean().name
}

fn sane(mut c: Controls) -> Controls {
    let fix = |v: f32| if v.is_finite() { v.clamp(-100.0, 100.0) } else { 0.0 };
    c.walk = fix(c.walk);
    c.aim = c.aim.map(fix);
    c
}

/// What the host asked for: a map, and a grade and length for the maps that generate their route.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Spec {
    pub map: usize,
    pub grade: u8,
    /// Index into `LENGTHS`.
    pub length: usize,
}

impl Spec {
    pub const PRACTICE: Spec = Spec { map: GYM, grade: 0, length: 0 };

    fn build(self) -> &'static Gym {
        if self.map == GYM {
            practice()
        } else {
            // Small, and rarely more than a few per run, so it can simply live for ever.
            Box::leak(Box::new(crate::setter::set(self.map, self.grade, self.length, unique_id() as u32)))
        }
    }
}

struct Peer {
    addr: SocketAddr,
    seq: u32,
    heard: Instant,
    slots: [Option<u8>; MAX_LOCAL],
}

pub struct Server {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    pub addr: SocketAddr,
}

impl Server {
    /// `lan` listens for the whole network; otherwise only this computer can connect.
    pub fn start(lan: bool, name: &str, spec: Spec) -> io::Result<Server> {
        if lan {
            Self::bind((Ipv4Addr::UNSPECIFIED, PORT).into(), name, spec)
        } else {
            Self::bind((Ipv4Addr::LOCALHOST, 0).into(), name, spec)
        }
    }

    pub fn bind(addr: SocketAddr, name: &str, spec: Spec) -> io::Result<Server> {
        let sock = UdpSocket::bind(addr)?;
        sock.set_nonblocking(true)?;
        let addr = sock.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, name) = (stop.clone(), clean_name(name));
        let thread = std::thread::Builder::new().name("server".into()).spawn(move || serve(sock, &flag, name, spec))?;
        Ok(Server { stop, thread: Some(thread), addr })
    }

    /// Address for a client on this same computer.
    pub fn local(&self) -> SocketAddr {
        (Ipv4Addr::LOCALHOST, self.addr.port()).into()
    }

    /// Blocks until the server stops (dedicated-server mode).
    pub fn wait(mut self) {
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn unique_id() -> u64 {
    static N: AtomicU64 = AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64);
    t ^ ((std::process::id() as u64) << 40) ^ N.fetch_add(1, Ordering::Relaxed)
}

fn serve(sock: UdpSocket, stop: &AtomicBool, name: String, spec: Spec) {
    let server = unique_id();
    // Setting a route takes a moment, so it happens here rather than freezing the window.
    let gym = spec.build();
    let route = &gym.routes[0];
    let level = encode(&ToClient::Level { map: gym.map as u8, grade: route.grade, holds: gym.wild_holds() });
    let mut world = World::new(gym);
    let mut peers: Vec<Peer> = vec![];
    let mut tick = 0u32;
    let mut buf = [0u8; 2048];
    let step = Duration::from_secs_f32(DT);
    let mut next = Instant::now();

    while !stop.load(Ordering::Relaxed) {
        // Bounded, so a flood of packets can't stop the simulation.
        for _ in 0..512 {
            match sock.recv_from(&mut buf) {
                Ok((n, from)) => receive(&sock, &mut world, &mut peers, &buf[..n], from, server, &name),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => {} // e.g. a client's port closed; its timeout handles it
            }
        }

        let now = Instant::now();
        if now.saturating_duration_since(next) > Duration::from_millis(250) {
            next = now; // the machine slept or stalled: don't fast-forward
        }
        let mut stepped = false;
        while next <= now {
            world.step();
            tick = tick.wrapping_add(1);
            next += step;
            stepped = true;
        }
        if stepped {
            peers.retain(|p| {
                let alive = now.duration_since(p.heard) < TIMEOUT;
                if !alive {
                    world.players.retain(|w| !p.slots.contains(&Some(w.id)));
                }
                alive
            });
            let mut snap = Snapshot {
                tick,
                you: [None; MAX_LOCAL],
                players: world.players.iter().map(View::of).collect(),
                board: world.board,
            };
            let bios = (tick % 15 == 0).then(|| {
                encode(&ToClient::Bios(world.players.iter().map(|p| (p.id, p.profile.bio.clone())).collect()))
            });
            for p in &peers {
                if let Some(b) = &bios {
                    let _ = sock.send_to(b, p.addr);
                    let _ = sock.send_to(&level, p.addr);
                }
                snap.you = p.slots;
                let msg = ToClient::Snap(snap);
                let _ = sock.send_to(&encode(&msg), p.addr);
                let ToClient::Snap(s) = msg else { unreachable!() };
                snap = s;
            }
        }
        std::thread::sleep(next.saturating_duration_since(Instant::now()).min(Duration::from_millis(3)));
    }
    for p in &peers {
        for _ in 0..3 {
            let _ = sock.send_to(&encode(&ToClient::Bye), p.addr);
        }
    }
}

fn receive(
    sock: &UdpSocket,
    world: &mut World,
    peers: &mut Vec<Peer>,
    data: &[u8],
    from: SocketAddr,
    server: u64,
    name: &str,
) {
    let info = || encode(&ToClient::Info { server, name: name.into(), players: world.players.len() as u8 });
    match decode::<ToServer>(data) {
        // Answering in our version lets the other side notice the mismatch.
        Decoded::Msg(ToServer::Discover) | Decoded::WrongVersion => {
            let _ = sock.send_to(&info(), from);
        }
        Decoded::Msg(ToServer::Bye) => {
            if let Some(i) = peers.iter().position(|p| p.addr == from) {
                let gone = peers.remove(i);
                world.players.retain(|w| !gone.slots.contains(&Some(w.id)));
            }
        }
        Decoded::Msg(ToServer::Input { seq, players }) => {
            let i = match peers.iter().position(|p| p.addr == from) {
                Some(i) => i,
                None if peers.len() < MAX_PLAYERS * 2 => {
                    peers.push(Peer { addr: from, seq: 0, heard: Instant::now(), slots: [None; MAX_LOCAL] });
                    peers.len() - 1
                }
                None => return,
            };
            let peer = &mut peers[i];
            if seq <= peer.seq {
                return; // late or duplicate
            }
            peer.seq = seq;
            peer.heard = Instant::now();
            for slot in 0..MAX_LOCAL {
                let input = players.iter().find(|p| p.0 as usize == slot).map(|p| (sane(p.1.clone()), p.2.clean()));
                match (peer.slots[slot], input) {
                    (Some(id), Some((input, profile))) => {
                        if let Some(p) = world.players.iter_mut().find(|p| p.id == id) {
                            p.input = input;
                            p.profile = profile; // edits show up live
                        }
                    }
                    (None, Some((input, profile))) => {
                        peer.slots[slot] = world.join(profile, input);
                    }
                    (Some(id), None) => {
                        world.players.retain(|p| p.id != id);
                        peer.slots[slot] = None;
                    }
                    (None, None) => {}
                }
            }
        }
        Decoded::Junk => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lost {
    Timeout,
    HostLeft,
    WrongVersion,
}

pub struct Client {
    sock: UdpSocket,
    seq: u32,
    heard: Instant,
    /// The map, once the host has told us.
    pub gym: Option<&'static Gym>,
    pub snap: Option<Snapshot>,
    pub bios: [String; MAX_PLAYERS],
    pub lost: Option<Lost>,
}

impl Client {
    pub fn connect(addr: SocketAddr) -> io::Result<Client> {
        let bind = if addr.ip().is_loopback() { Ipv4Addr::LOCALHOST } else { Ipv4Addr::UNSPECIFIED };
        let sock = UdpSocket::bind((bind, 0))?;
        sock.connect(addr)?;
        sock.set_nonblocking(true)?;
        Ok(Client { sock, seq: 0, heard: Instant::now(), gym: None, snap: None, bios: Default::default(), lost: None })
    }

    pub fn send(&mut self, players: Vec<Seat>) {
        self.seq += 1;
        let _ = self.sock.send(&encode(&ToServer::Input { seq: self.seq, players }));
    }

    /// Takes in everything that has arrived. Returns true if there is a newer snapshot.
    pub fn poll(&mut self) -> bool {
        let mut buf = [0u8; 4096];
        let mut fresh = false;
        for _ in 0..256 {
            match self.sock.recv(&mut buf) {
                Ok(n) => match decode::<ToClient>(&buf[..n]) {
                    Decoded::Msg(ToClient::Snap(s)) if self.gym.is_some_and(|g| s.players.iter().all(|v| v.valid(g))) => {
                        self.heard = Instant::now();
                        if self.snap.as_ref().is_none_or(|old| s.tick > old.tick) {
                            self.snap = Some(s);
                            fresh = true;
                        }
                    }
                    // Only the first one counts, so a broken host can't fill our memory with maps.
                    Decoded::Msg(ToClient::Level { map, grade, holds }) if self.gym.is_none() => {
                        self.gym = if map as usize == GYM {
                            Some(practice())
                        } else {
                            wild(map as usize, grade, &holds).map(|g| &*Box::leak(Box::new(g)))
                        };
                    }
                    Decoded::Msg(ToClient::Bios(list)) => {
                        self.bios = Default::default();
                        for (id, bio) in list {
                            if let Some(b) = self.bios.get_mut(id as usize).filter(|_| bio.len() <= BIO_LEN) {
                                *b = bio;
                            }
                        }
                    }
                    Decoded::Msg(ToClient::Bye) => self.lost = Some(Lost::HostLeft),
                    Decoded::WrongVersion => self.lost = Some(Lost::WrongVersion),
                    _ => {}
                },
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => {} // "connection refused" while the host is starting; the timeout decides
            }
        }
        if self.lost.is_none() && self.heard.elapsed() > TIMEOUT {
            self.lost = Some(Lost::Timeout);
        }
        fresh
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        for _ in 0..3 {
            let _ = self.sock.send(&encode(&ToServer::Bye));
        }
    }
}

#[derive(Clone, Debug)]
pub struct Found {
    pub server: u64,
    pub name: String,
    pub players: u8,
    pub addr: SocketAddr,
    pub compatible: bool,
    seen: Instant,
}

/// Looks for games on the local network.
pub struct Finder {
    sock: UdpSocket,
    port: u16,
    asked: Option<Instant>,
    pub found: Vec<Found>,
}

impl Finder {
    pub fn new(port: u16) -> io::Result<Finder> {
        let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        sock.set_broadcast(true)?;
        sock.set_nonblocking(true)?;
        Ok(Finder { sock, port, asked: None, found: vec![] })
    }

    pub fn poll(&mut self) {
        if self.asked.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            self.asked = Some(Instant::now());
            let msg = encode(&ToServer::Discover);
            for ip in [Ipv4Addr::BROADCAST, Ipv4Addr::LOCALHOST] {
                let _ = self.sock.send_to(&msg, (ip, self.port));
            }
        }
        let mut buf = [0u8; 512];
        for _ in 0..64 {
            let (n, addr) = match self.sock.recv_from(&mut buf) {
                Ok(x) => x,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(_) => continue,
            };
            let f = match decode::<ToClient>(&buf[..n]) {
                Decoded::Msg(ToClient::Info { server, name, players }) => {
                    Found { server, name: clean_name(&name), players, addr, compatible: true, seen: Instant::now() }
                }
                Decoded::WrongVersion => {
                    Found { server: 0, name: "OTHER VERSION".into(), players: 0, addr, compatible: false, seen: Instant::now() }
                }
                _ => continue,
            };
            // The same host can answer on several addresses.
            let same = |o: &Found| if f.compatible { o.server == f.server } else { o.addr == f.addr };
            if let Some(i) = self.found.iter().position(same) {
                let addr = self.found[i].addr;
                self.found[i] = Found { addr, ..f };
            } else if self.found.len() < 32 {
                self.found.push(f);
            }
        }
        self.found.retain(|f| f.seen.elapsed() < Duration::from_secs(4));
    }
}

/// This computer's address on the network. Nothing is sent: connecting a UDP socket only
/// picks the outgoing interface.
pub fn lan_ip() -> Option<String> {
    let sock = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    sock.connect((Ipv4Addr::new(192, 168, 255, 254), 9)).ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_unspecified() && !ip.is_loopback()).then(|| ip.to_string())
}

/// Accepts "192.168.1.20" or "192.168.1.20:47777".
pub fn parse_addr(text: &str) -> Option<SocketAddr> {
    let t = text.trim();
    t.parse().ok().or_else(|| t.parse::<Ipv4Addr>().ok().map(|ip| (ip, PORT).into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn local_server() -> Server {
        Server::bind((Ipv4Addr::LOCALHOST, 0).into(), "test gym", Spec::PRACTICE).unwrap()
    }

    fn until(what: &str, secs: f32, mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed().as_secs_f32() < secs, "timed out: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn pads(name: &str, n: u8) -> Vec<Seat> {
        (0..n).map(|i| (i, Controls::default(), format!("{name}{}", i + 1).as_str().into())).collect()
    }

    #[test]
    fn couch_and_lan_players_share_one_gym() {
        let server = local_server();
        let mut a = Client::connect(server.local()).unwrap();
        let mut b = Client::connect(server.local()).unwrap();
        until("both computers see 3 players", 3.0, || {
            a.send(pads("ann", 2));
            b.send(pads("bob", 1));
            a.poll();
            b.poll();
            [&a, &b].iter().all(|c| c.snap.as_ref().is_some_and(|s| s.players.len() == 3))
        });
        let (sa, sb) = (a.snap.clone().unwrap(), b.snap.clone().unwrap());
        assert!(sa.you[0].is_some() && sa.you[1].is_some() && sa.you[2].is_none());
        assert!(!sa.you.contains(&sb.you[0]));
        assert!(sa.players.iter().any(|p| p.name == "ANN2"));

        // B walks, A sees it.
        let id = sb.you[0].unwrap();
        let x0 = sa.players.iter().find(|p| p.id == id).unwrap().s[0];
        until("A sees B walk", 3.0, || {
            a.send(pads("ann", 2));
            b.send(vec![(0, Controls { walk: 1.0, ..Default::default() }, "bob1".into())]);
            a.poll();
            b.poll();
            a.snap.as_ref().unwrap().players.iter().any(|p| p.id == id && p.s[0] > x0 + 0.5)
        });

        // Bios arrive, and an edit made mid-game reaches the other computer.
        let mut me = Profile { bio: "hello".into(), ..Profile::from("bob1") };
        me.look.hair = 5;
        until("A sees B's new look and bio", 3.0, || {
            a.send(pads("ann", 2));
            b.send(vec![(0, Controls::default(), me.clone())]);
            a.poll();
            b.poll();
            a.bios[id as usize] == "hello"
                && a.snap.as_ref().unwrap().players.iter().any(|p| p.id == id && p.look.hair == 5)
        });

        // A couch player leaves; then a whole computer leaves.
        until("couch player 2 left", 3.0, || {
            a.send(pads("ann", 1));
            a.poll();
            a.snap.as_ref().unwrap().players.len() == 2
        });
        drop(b);
        until("B left", 3.0, || {
            a.send(pads("ann", 1));
            a.poll();
            a.snap.as_ref().unwrap().players.len() == 1
        });
        drop(server);
        until("A told host left", 3.0, || {
            a.poll();
            a.lost == Some(Lost::HostLeft)
        });
    }

    #[test]
    fn a_generated_route_reaches_every_computer() {
        let spec = Spec { map: crate::map::DESERT, grade: 4, length: 3 };
        let server = Server::bind((Ipv4Addr::LOCALHOST, 0).into(), "wild", spec).unwrap();
        let mut cs: Vec<Client> = (0..2).map(|_| Client::connect(server.local()).unwrap()).collect();
        until("both have the map and a snapshot", 20.0, || {
            for c in &mut cs {
                c.send(pads("x", 1));
                c.poll();
            }
            cs.iter().all(|c| c.snap.is_some())
        });
        let [a, b] = [0, 1].map(|i| cs[i].gym.unwrap());
        assert_eq!((a.map, a.routes[0].grade), (crate::map::DESERT, 4));
        assert_eq!(a.wild_holds(), b.wild_holds());
        let level = ToClient::Level { map: 2, grade: 4, holds: a.wild_holds() };
        assert!(encode(&level).len() < 1400, "an epic route fits in one packet");
        assert!(wild(1, 3, &[(f32::NAN, 1.0, Kind::Jug); 5]).is_none() && wild(9, 3, &a.wild_holds()).is_none());
    }

    #[test]
    fn full_gym_and_hostile_packets_are_survived() {
        let server = local_server();
        let raw = UdpSocket::bind("127.0.0.1:0").unwrap();
        let mut junk = HEADER.to_vec();
        for i in 0..300u32 {
            junk.push((i * 97 % 251) as u8);
            raw.send_to(&junk, server.local()).unwrap();
            raw.send_to(&junk[5..], server.local()).unwrap();
        }
        let evil = Controls { walk: f32::NAN, limb: Some(200), aim: [f32::INFINITY, f32::NAN], act: 9, drop: 1, cheer: 1 };
        let look = Look { skin: 255, hair: 255, hair_color: 255, extra: 255, shirt: 255, pants: 255, shoes: 255 };
        let rude = Profile { name: "\u{1F9D7} a very long name".into(), bio: "b\n".repeat(100), look };
        let mut cs: Vec<Client> = (0..3).map(|_| Client::connect(server.local()).unwrap()).collect();
        until("8 of 12 fit", 3.0, || {
            for c in &mut cs {
                c.send((0..4).map(|s| (s, evil.clone(), rude.clone())).collect());
                c.poll();
            }
            cs.iter().all(|c| c.snap.as_ref().is_some_and(|s| s.players.len() == MAX_PLAYERS))
        });
        let s = cs[0].snap.clone().unwrap();
        assert!(s.players.iter().all(|p| p.s[0].is_finite() && p.name.len() <= NAME_LEN));
        until("bios arrive trimmed", 3.0, || {
            cs[0].poll();
            cs[0].bios.iter().all(|b| !b.is_empty() && b.len() <= BIO_LEN)
        });
        let seated: usize = cs.iter().map(|c| c.snap.as_ref().unwrap().you.iter().flatten().count()).sum();
        assert_eq!(seated, MAX_PLAYERS);
        // A full gym still fits in one unfragmented Wi-Fi packet.
        let size = encode(&ToClient::Snap(s)).len();
        assert!(size < 1400, "snapshot is {size} bytes");
    }

    #[test]
    fn finder_lists_a_host_once_and_flags_other_versions() {
        let server = Server::bind((Ipv4Addr::UNSPECIFIED, 0).into(), "test gym", Spec::PRACTICE).unwrap();
        let mut f = Finder::new(server.addr.port()).unwrap();
        until("server found", 3.0, || {
            f.poll();
            !f.found.is_empty()
        });
        std::thread::sleep(Duration::from_millis(100));
        f.poll();
        assert_eq!(f.found.len(), 1);
        assert_eq!(f.found[0].name, "TEST GYM");

        let raw = UdpSocket::bind("127.0.0.1:0").unwrap();
        raw.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        raw.send_to(b"CRUX\x63old", server.local()).unwrap();
        let mut b = [0; 100];
        assert!(raw.recv(&mut b).unwrap() > 5);
    }

    #[test]
    fn silent_clients_time_out() {
        let server = local_server();
        let mut a = Client::connect(server.local()).unwrap();
        let quiet = UdpSocket::bind("127.0.0.1:0").unwrap();
        let msg = encode(&ToServer::Input { seq: 1, players: pads("q", 1) });
        quiet.send_to(&msg, server.local()).unwrap();
        let mut count = |want: usize| {
            until("player count", 8.0, || {
                a.send(pads("ann", 1));
                a.poll();
                a.snap.as_ref().is_some_and(|s| s.players.len() == want)
            })
        };
        count(2);
        count(1);
    }

    #[test]
    fn addresses_parse() {
        assert_eq!(parse_addr(" 192.168.1.20 "), Some("192.168.1.20:47777".parse().unwrap()));
        assert_eq!(parse_addr("10.0.0.2:5000"), Some("10.0.0.2:5000".parse().unwrap()));
        assert_eq!(parse_addr("my house"), None);
    }
}
