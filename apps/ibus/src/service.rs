//! IBus's protocol over D-Bus: the factory (`org.freedesktop.IBus.Factory`, which makes an engine object for each context the daemon
//! asks for) and the engine objects (`org.freedesktop.IBus.Engine`: the calls the daemon makes, the signals the engine sends, the
//! properties it reads and writes), served on a connection that is given: IBus's own bus when the program runs (`main.rs`), a
//! peer-to-peer one in the tests.
//!
//! All the decisions are in [`crate::hub`]; this file only moves them over the wire. A call is answered after the signals that came
//! with it were sent ([`Pump::flush`]), and calls are handled in the order they come (`spawn = false`), because the daemon sends
//! `SetSurroundingText` and `ProcessKeyEvent` one after the other and the engine must see them so.

use crate::hub::{EngineId, Hub, Out};
use crate::panel::Action;
use crate::wire;
use async_lock::Mutex as AsyncMutex;
use std::sync::{Arc, OnceLock};
use zbus::object_server::ObjectServer;
use zbus::wire::OwnedObjectPath;
use zbus::{Connection, interface};

pub const BUS_NAME: &str = "org.freedesktop.IBus.Grayling";
pub const FACTORY_PATH: &str = "/org/freedesktop/IBus/Factory";
pub const ENGINE_NAME: &str = "grayling";
pub const ENGINE_IFACE: &str = "org.freedesktop.IBus.Engine";
pub const ENGINE_PATH: &str = "/org/freedesktop/IBus/Engine";

pub fn engine_path(id: EngineId) -> String {
    format!("{ENGINE_PATH}/{id}")
}

/// Sends what the hub queued, in order, one flush at a time.
#[derive(Clone)]
pub struct Pump {
    conn: Arc<OnceLock<Connection>>,
    hub: Arc<Hub>,
    order: Arc<AsyncMutex<()>>,
    timer: std::sync::mpsc::Sender<(std::time::Instant, EngineId, bool)>,
}

impl Pump {
    fn new(hub: Arc<Hub>) -> Pump {
        // One thread keeps the requests for text that wait a moment (after a key the program has not yet handled).
        let (timer, due) = std::sync::mpsc::channel::<(std::time::Instant, EngineId, bool)>();
        let h = hub.clone();
        let _ = std::thread::Builder::new().name("grayling-ibus-timer".into()).spawn(move || {
            let mut waiting: Vec<(std::time::Instant, EngineId, bool)> = Vec::new();
            loop {
                let next = waiting.iter().map(|w| w.0).min();
                let got = match next {
                    Some(t) => due.recv_timeout(t.saturating_duration_since(std::time::Instant::now())),
                    None => due.recv().map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected),
                };
                match got {
                    Ok(w) => waiting.push(w),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
                let now = std::time::Instant::now();
                let (ready, rest): (Vec<_>, Vec<_>) = waiting.drain(..).partition(|w| w.0 <= now);
                waiting = rest;
                for (_, id, again) in ready {
                    if again {
                        h.repeat_preedit(id);
                    } else {
                        h.queue(id, Out::Require { after_ms: 0 });
                    }
                }
            }
        });
        Pump { conn: Arc::new(OnceLock::new()), hub, order: Arc::new(AsyncMutex::new(())), timer }
    }

    /// Sends everything that is queued.
    pub async fn flush(&self) {
        let _turn = self.order.lock().await;
        for a in self.hub.take_outbox() {
            if let Out::Require { after_ms } | Out::Again { after_ms } = a.out
                && after_ms > 0
            {
                let _ = self.timer.send((
                    std::time::Instant::now() + std::time::Duration::from_millis(after_ms),
                    a.engine,
                    matches!(a.out, Out::Again { .. }),
                ));
                continue;
            }
            // A signal that cannot be sent (the connection is closing) is dropped: the program asks again by itself.
            let _ = self.emit(a.engine, &a.out).await;
            if matches!(a.out, Out::Require { .. }) {
                self.hub.required(a.engine);
            }
        }
    }

    async fn emit(&self, id: EngineId, out: &Out) -> zbus::Result<()> {
        let path = engine_path(id);
        let Some(c) = self.conn.get() else { return Ok(()) };
        let none = None::<&str>;
        match out {
            Out::Commit(t) => c.emit_signal(none, path, ENGINE_IFACE, "CommitText", &(wire::text_arg(t, &[]),)).await,
            Out::Preedit { text, attrs } => {
                c.emit_signal(
                    none,
                    path,
                    ENGINE_IFACE,
                    "UpdatePreeditText",
                    &(wire::text_arg(text, attrs), 0u32, true, wire::PREEDIT_CLEAR),
                )
                .await
            }
            Out::HidePreedit => c.emit_signal(none, path, ENGINE_IFACE, "HidePreeditText", &()).await,
            Out::Aux(t) => c.emit_signal(none, path, ENGINE_IFACE, "UpdateAuxiliaryText", &(wire::text_arg(t, &[]), true)).await,
            Out::AuxMarked { text, attrs } => {
                c.emit_signal(none, path, ENGINE_IFACE, "UpdateAuxiliaryText", &(wire::text_arg(text, attrs), true)).await
            }
            Out::HideAux => c.emit_signal(none, path, ENGINE_IFACE, "HideAuxiliaryText", &()).await,
            Out::Delete { offset, n } => c.emit_signal(none, path, ENGINE_IFACE, "DeleteSurroundingText", &(*offset, *n)).await,
            Out::Forward { keyval, keycode, state } => {
                c.emit_signal(none, path, ENGINE_IFACE, "ForwardKeyEvent", &(*keyval, *keycode, *state)).await
            }
            Out::Require { .. } => c.emit_signal(none, path, ENGINE_IFACE, "RequireSurroundingText", &()).await,
            Out::Again { .. } => Ok(()),
            Out::RegisterProps(p) => {
                c.emit_signal(none, path, ENGINE_IFACE, "RegisterProperties", &(wire::prop_list(std::slice::from_ref(p)),)).await
            }
            Out::UpdateProp(p) => c.emit_signal(none, path, ENGINE_IFACE, "UpdateProperty", &(wire::property(p),)).await,
        }
    }

    /// Sends what is queued for as long as the hub has something, forever.
    pub async fn run(&self) {
        while !self.hub.is_down() {
            self.flush().await;
            self.hub.woken().await;
        }
    }
}

/// `org.freedesktop.IBus.Factory`.
pub struct Factory {
    hub: Arc<Hub>,
    pump: Pump,
}

#[interface(name = "org.freedesktop.IBus.Factory")]
impl Factory {
    /// Makes the engine object for a context: its path is `/org/freedesktop/IBus/Engine/<n>`.
    async fn create_engine(&self, name: &str, #[zbus(object_server)] server: &ObjectServer) -> zbus::fdo::Result<OwnedObjectPath> {
        if name != ENGINE_NAME {
            return Err(zbus::fdo::Error::InvalidArgs(format!("there is no engine {name:?} here")));
        }
        let id = self.hub.create_engine();
        let path = engine_path(id);
        let engine = Engine { id, hub: self.hub.clone(), pump: self.pump.clone() };
        server.at(path.as_str(), engine).await?;
        OwnedObjectPath::try_from(path).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }
}

/// `org.freedesktop.IBus.Engine`: one object for each context (or one for all, when the daemon shares the engine).
pub struct Engine {
    id: EngineId,
    hub: Arc<Hub>,
    pump: Pump,
}

#[interface(name = "org.freedesktop.IBus.Engine", spawn = false)]
impl Engine {
    async fn process_key_event(&self, keyval: u32, keycode: u32, state: u32) -> bool {
        let handled = self.hub.process_key(self.id, keyval, keycode, state);
        // The pre-edit is hidden or shortened before the program is told to go on with the key.
        self.pump.flush().await;
        handled
    }

    async fn set_cursor_location(&self, x: i32, y: i32, w: i32, h: i32) {
        self.hub.set_cursor_location(self.id, x, y, w, h);
        self.pump.flush().await;
    }

    fn process_hand_writing_event(&self, _coordinates: Vec<f64>) {}

    fn cancel_hand_writing(&self, _n_strokes: u32) {}

    fn set_capabilities(&self, caps: u32) {
        self.hub.set_capabilities(self.id, caps);
    }

    async fn property_activate(&self, name: &str, state: u32) {
        if self.hub.property_activate(self.id, name, state) == Action::OpenSettings {
            crate::open_settings(self.hub.settings_program());
        }
        self.pump.flush().await;
    }

    fn property_show(&self, _name: &str) {}

    fn property_hide(&self, _name: &str) {}

    fn candidate_clicked(&self, _index: u32, _button: u32, _state: u32) {}

    async fn focus_in(&self) {
        self.hub.focus_in(self.id, &engine_path(self.id), "");
        self.pump.flush().await;
    }

    async fn focus_in_id(&self, object_path: &str, client: &str) {
        self.hub.focus_in(self.id, object_path, client);
        self.pump.flush().await;
    }

    fn focus_out(&self) {
        self.hub.focus_out(self.id, None);
    }

    fn focus_out_id(&self, object_path: &str) {
        self.hub.focus_out(self.id, Some(object_path));
    }

    fn reset(&self) {
        self.hub.reset(self.id);
    }

    fn enable(&self) {}

    fn disable(&self) {}

    fn page_up(&self) {}

    fn page_down(&self) {}

    fn cursor_up(&self) {}

    fn cursor_down(&self) {}

    async fn set_surrounding_text(&self, text: zbus::wire::OwnedVariant, cursor_pos: u32, anchor_pos: u32) -> zbus::fdo::Result<()> {
        let Some(t) = wire::read_text(&text) else {
            return Err(zbus::fdo::Error::InvalidArgs("the text is not an IBusText".to_string()));
        };
        self.hub.set_surrounding(self.id, &t, cursor_pos, anchor_pos);
        Ok(())
    }

    fn panel_extension_received(&self, _event: zbus::wire::OwnedVariant) {}

    fn panel_extension_register_keys(&self, _data: zbus::wire::OwnedVariant) {}

    /// The engine needs the program's text: the daemon asks the program for it at each focus.
    #[zbus(property)]
    fn active_surrounding_text(&self) -> bool {
        true
    }

    /// The engine wants `FocusInId`, which says which context has the focus and what program it is.
    #[zbus(property)]
    fn focus_id(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn set_content_type(&self, value: (u32, u32)) {
        self.hub.set_content_type(self.id, value.0, value.1);
    }
}

/// The service before it has a connection: put its factory in the connection's builder with [`Service::install`] (so that calls are
/// answered from the first one: an object server started later misses calls that came before it listened), then [`Service::attach`] the
/// connection that was built, and run [`Pump::run`].
pub struct Service {
    pub pump: Pump,
    factory: Option<Factory>,
}

impl Service {
    pub fn new(hub: &Arc<Hub>) -> Service {
        let pump = Pump::new(hub.clone());
        Service { factory: Some(Factory { hub: hub.clone(), pump: pump.clone() }), pump }
    }

    /// Serves the factory at its path on the connection `builder` makes.
    pub fn install<'a>(&mut self, builder: zbus::connection::Builder<'a>) -> zbus::connection::Builder<'a> {
        let factory = self.factory.take().expect("installed once");
        builder.serve_at(FACTORY_PATH, factory)
    }

    /// Gives the pump the connection it sends signals on.
    pub fn attach(&self, conn: &Connection) {
        let _ = self.pump.conn.set(conn.clone());
    }
}
