//! A fake IBus daemon and a fake program, for the tests: the engine is served on one end of a peer-to-peer connection and the test is the
//! daemon on the other. The program is a text box that does what GTK does: it sends the daemon's calls (`FocusInId`, `SetCapabilities`,
//! `SetSurroundingText` when asked, `SetCursorLocation`, `ProcessKeyEvent`) and applies the engine's signals (`CommitText`,
//! `DeleteSurroundingText`, `ForwardKeyEvent`) to its text.
#![allow(dead_code)]

use futures_lite::StreamExt;
use futures_lite::future::{or, poll_once, yield_now};
use grayling_app::bag::Bag;
use grayling_app::clock::SystemClock;
use grayling_app::keys::MemoryKeyStore;
use grayling_app::{Config, SettingsFile, spawn};
use grayling_ibus::hub::{self, Hub, IbusSystem};
use grayling_ibus::service::{self, ENGINE_IFACE, FACTORY_PATH, Pump};
use grayling_ibus::wire::{self, Attr, Variant};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zbus::connection::Builder;
use zbus::{Connection, MessageStream};

pub const CAPS_ALL: u32 = 0b11_1111;

/// What the engine sent, as a program sees it.
#[derive(Debug, Clone, PartialEq)]
pub enum Seen {
    Commit(String),
    Preedit { text: String, attrs: Vec<Attr>, cursor: u32, visible: bool, mode: u32 },
    HidePreedit,
    Aux { text: String, visible: bool },
    HideAux,
    Delete { offset: i32, n: u32 },
    Forward { keyval: u32, keycode: u32, state: u32 },
    Require,
    RegisterProps,
    UpdateProp,
    Other(String),
}

fn attrs_of(list: &Variant<'_>) -> Vec<Attr> {
    let Variant::Structure(s) = list else { return Vec::new() };
    let Some(Variant::Array(items)) = s.fields().get(2) else { return Vec::new() };
    items
        .iter()
        .filter_map(|a| {
            let mut a = a;
            while let Variant::Variant(i) = a {
                a = i;
            }
            let Variant::Structure(a) = a else { return None };
            let f = a.fields();
            let n = |i: usize| match f.get(i) {
                Some(Variant::U32(x)) => Some(*x),
                _ => None,
            };
            Some(Attr { kind: n(2)?, value: n(3)?, start: n(4)?, end: n(5)? })
        })
        .collect()
}

fn text_of(v: &Variant<'_>) -> (String, Vec<Attr>) {
    let mut v = v;
    while let Variant::Variant(i) = v {
        v = i;
    }
    let Variant::Structure(s) = v else { return (String::new(), Vec::new()) };
    let f = s.fields();
    let text = match f.get(2) {
        Some(Variant::Str(t)) => t.as_str().to_string(),
        _ => String::new(),
    };
    let mut attrs = Vec::new();
    if let Some(a) = f.get(3) {
        let mut a = a;
        while let Variant::Variant(i) = a {
            a = i;
        }
        attrs = attrs_of(a);
    }
    (text, attrs)
}

pub fn decode(msg: &zbus::Message) -> Option<Seen> {
    let h = msg.header();
    if h.message_type() != zbus::message::Type::Signal {
        return None;
    }
    let member = h.member()?.to_string();
    let body = msg.body();
    Some(match member.as_str() {
        "CommitText" => Seen::Commit(text_of(&body.deserialize::<(Variant<'_>,)>().ok()?.0).0),
        "UpdatePreeditText" => {
            let (v, cursor, visible, mode) = body.deserialize::<(Variant<'_>, u32, bool, u32)>().ok()?;
            let (text, attrs) = text_of(&v);
            Seen::Preedit { text, attrs, cursor, visible, mode }
        }
        "HidePreeditText" => Seen::HidePreedit,
        "UpdateAuxiliaryText" => {
            let (v, visible) = body.deserialize::<(Variant<'_>, bool)>().ok()?;
            Seen::Aux { text: text_of(&v).0, visible }
        }
        "HideAuxiliaryText" => Seen::HideAux,
        "DeleteSurroundingText" => {
            let (offset, n) = body.deserialize::<(i32, u32)>().ok()?;
            Seen::Delete { offset, n }
        }
        "ForwardKeyEvent" => {
            let (keyval, keycode, state) = body.deserialize::<(u32, u32, u32)>().ok()?;
            Seen::Forward { keyval, keycode, state }
        }
        "RequireSurroundingText" => Seen::Require,
        "RegisterProperties" => Seen::RegisterProps,
        "UpdateProperty" => Seen::UpdateProp,
        other => Seen::Other(other.to_string()),
    })
}

/// The text box.
#[derive(Default, Debug, Clone)]
pub struct Program {
    pub text: Vec<char>,
    pub caret: usize,
    /// What it shows as pre-edit now.
    pub preedit: Option<String>,
    pub aux: Option<String>,
    pub keys_forwarded: Vec<(u32, u32)>,
}

impl Program {
    pub fn text(&self) -> String {
        self.text.iter().collect()
    }

    pub fn set(&mut self, text: &str, caret: usize) {
        self.text = text.chars().collect();
        self.caret = caret;
    }

    pub fn insert(&mut self, s: &str) {
        for c in s.chars() {
            self.text.insert(self.caret, c);
            self.caret += 1;
        }
    }

    fn delete(&mut self, offset: i32, n: u32) {
        let from = (self.caret as i64 + i64::from(offset)).max(0) as usize;
        let to = (from + n as usize).min(self.text.len());
        self.text.drain(from..to);
        if self.caret > from {
            self.caret = from.max(self.caret.saturating_sub(n as usize)).min(self.text.len());
        }
        self.caret = self.caret.min(self.text.len());
    }
}

pub struct Rig {
    pub hub: Arc<Hub>,
    pub pump: Pump,
    pub client: Connection,
    pub server: Connection,
    pub stream: MessageStream,
    pub prog: Program,
    pub seen: Vec<Seen>,
    pub dir: tempfile::TempDir,
    pub engine: String,
    pub ctx: String,
    handle: Option<grayling_app::Handle>,
}

pub fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

impl Rig {
    /// Starts the engine on a peer-to-peer connection, with the loop of grayling-app over a fake host that has the harness brain.
    /// `with_loop`: false leaves the loop out (the hub alone is tested).
    pub async fn new(with_loop: bool) -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = UnixStream::pair().unwrap();
        let guid = zbus::Guid::generate();
        let mut config = hub::Config::new(dir.path().join("desktop.json"));
        config.hint = false;
        let hub = Hub::new(config);
        let mut svc = service::Service::new(&hub);
        let server = svc.install(Builder::unix_stream(a).server(guid).p2p()).build();
        let client = Builder::unix_stream(b).p2p().build();
        let (server, client) = futures_lite::future::zip(server, client).await;
        let (server, client) = (server.unwrap(), client.unwrap());
        svc.attach(&server);
        let pump = svc.pump.clone();
        let stream = MessageStream::from(&client);
        let handle = with_loop.then(|| {
            let clock = Arc::new(SystemClock::new());
            let bag = Bag::new(dir.path().join("bag"), Box::new(MemoryKeyStore::new()), clock.clone()).shared();
            spawn(Config {
                system: Box::new(IbusSystem::new(hub.clone())),
                link: Box::new(grayling_ibus::harness::link()),
                clock,
                settings: SettingsFile::open(dir.path().join("desktop.json")),
                bag,
                speech: grayling_app::plain_speech(),
            })
            .unwrap()
        });
        Rig {
            hub,
            pump,
            client,
            server,
            stream,
            prog: Program::default(),
            seen: Vec::new(),
            dir,
            engine: String::new(),
            ctx: String::new(),
            handle,
        }
    }

    /// Runs `body` while the pump sends what the hub queues.
    pub async fn with_pump<T>(&self, body: impl std::future::Future<Output = T>) -> T {
        let pump = self.pump.clone();
        or(body, async move {
            pump.run().await;
            unreachable!("the pump ends only when the hub is down")
        })
        .await
    }

    pub async fn call<B: serde::Serialize + zbus::wire::DynamicType>(
        &self,
        path: &str,
        iface: &str,
        member: &str,
        body: &B,
    ) -> zbus::Result<zbus::Message> {
        self.client.call_method(None::<&str>, path, Some(iface), member, body).await
    }

    /// `CreateEngine("grayling")`: the engine's object path.
    pub async fn create_engine(&mut self) -> String {
        let reply = self.call(FACTORY_PATH, "org.freedesktop.IBus.Factory", "CreateEngine", &("grayling",)).await.unwrap();
        let path: zbus::wire::OwnedObjectPath = reply.body().deserialize().unwrap();
        let p = path.to_string();
        self.engine = p.clone();
        p
    }

    pub async fn engine_call<B: serde::Serialize + zbus::wire::DynamicType>(&self, engine: &str, member: &str, body: &B) -> zbus::Message {
        self.call(engine, ENGINE_IFACE, member, body).await.unwrap_or_else(|e| panic!("{member}: {e}"))
    }

    pub async fn process_key(&mut self, engine: &str, keyval: u32, keycode: u32, state: u32) -> bool {
        let r = self.engine_call(engine, "ProcessKeyEvent", &(keyval, keycode, state)).await;
        self.drain();
        r.body().deserialize::<bool>().unwrap()
    }

    pub async fn focus_in(&mut self, engine: &str, ctx: &str, client: &str) {
        self.engine_call(engine, "FocusInId", &(ctx, client)).await;
        self.ctx = ctx.to_string();
        self.drain();
    }

    pub async fn focus_out(&mut self, engine: &str, ctx: &str) {
        self.engine_call(engine, "FocusOutId", &(ctx,)).await;
        self.drain();
        // The daemon and the program drop the pre-edit when the focus leaves (the mode is CLEAR: nothing is committed).
        self.prog.preedit = None;
        self.prog.aux = None;
    }

    pub async fn set_caps(&mut self, engine: &str, caps: u32) {
        self.engine_call(engine, "SetCapabilities", &(caps,)).await;
    }

    pub async fn set_content_type(&mut self, engine: &str, purpose: u32, hints: u32) {
        let r = self
            .call(engine, "org.freedesktop.DBus.Properties", "Set", &(ENGINE_IFACE, "ContentType", Variant::new((purpose, hints))))
            .await;
        r.unwrap();
    }

    pub async fn send_surrounding(&mut self, engine: &str) {
        let s: String = self.prog.text();
        self.engine_call(engine, "SetSurroundingText", &(wire::text(&s, &[]), self.prog.caret as u32, self.prog.caret as u32)).await;
        let x = 10 + 8 * self.prog.caret as i32;
        self.engine_call(engine, "SetCursorLocation", &(x, 100i32, 1i32, 16i32)).await;
    }

    /// What arrived and was not looked at yet, applied to the program.
    pub fn drain(&mut self) -> Vec<Seen> {
        let mut got = Vec::new();
        while let Some(Some(Ok(m))) = futures_lite::future::block_on(poll_once(self.stream.next())) {
            if let Some(s) = decode(&m) {
                got.push(s);
            }
        }
        for s in &got {
            match s {
                Seen::Commit(t) => self.prog.insert(t),
                Seen::Delete { offset, n } => self.prog.delete(*offset, *n),
                Seen::Preedit { text, visible, .. } => self.prog.preedit = visible.then(|| text.clone()),
                Seen::HidePreedit => self.prog.preedit = None,
                Seen::Aux { text, visible } => self.prog.aux = visible.then(|| text.clone()),
                Seen::HideAux => self.prog.aux = None,
                Seen::Forward { keyval, state, .. } => {
                    self.prog.keys_forwarded.push((*keyval, *state));
                    if *state & grayling_ibus::keys::RELEASE == 0 {
                        // The program types it: a tab character, or the caret moves.
                        match *keyval {
                            grayling_ibus::keys::KEY_TAB => self.prog.insert("\t"),
                            grayling_ibus::keys::KEY_RIGHT => self.prog.caret = (self.prog.caret + 1).min(self.prog.text.len()),
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        self.seen.extend(got.iter().cloned());
        got
    }

    /// Types a character as the program does: the engine sees the key first; when it lets it go, the program inserts it.
    pub async fn type_char(&mut self, engine: &str, c: char) -> bool {
        let keyval = if (c as u32) < 0x100 { c as u32 } else { 0x0100_0000 + c as u32 };
        let handled = self.process_key(engine, keyval, 38, 0).await;
        if !handled {
            self.prog.insert(&c.to_string());
        }
        // The release.
        self.engine_call(engine, "ProcessKeyEvent", &(keyval, 38u32, grayling_ibus::keys::RELEASE)).await;
        handled
    }

    pub async fn type_str(&mut self, engine: &str, s: &str, gap_ms: u64) {
        for c in s.chars() {
            self.type_char(engine, c).await;
            self.settle(engine, gap_ms).await;
        }
    }

    /// Lets the engine and the loop talk for `ms`: signals are applied, and a request for surrounding text is answered as GTK does.
    pub async fn settle(&mut self, engine: &str, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        loop {
            // Let the pump and the loop work.
            for _ in 0..3 {
                pause(2);
                yield_now().await;
            }
            let got = self.drain();
            if got.contains(&Seen::Require) {
                self.send_surrounding(engine).await;
                // The engine sends nothing for a repeat: the answer to it is another round.
                continue;
            }
            if Instant::now() >= end {
                break;
            }
        }
    }

    /// Settles until `cond` holds or `ms` have passed.
    pub async fn until(&mut self, engine: &str, ms: u64, cond: impl Fn(&Rig) -> bool) -> bool {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.settle(engine, 10).await;
            if cond(self) {
                return true;
            }
        }
        cond(self)
    }

    pub fn stop(&mut self) {
        if let Some(h) = self.handle.take() {
            h.quit();
        }
        self.hub.shutdown();
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Runs a test body with the pump going.
pub fn run<F, Fut>(with_loop: bool, f: F)
where
    F: FnOnce(Rig) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    zbus::block_on(async {
        let rig = Rig::new(with_loop).await;
        let pump = rig.pump.clone();
        or(f(rig), async move {
            pump.run().await;
        })
        .await;
    });
}
