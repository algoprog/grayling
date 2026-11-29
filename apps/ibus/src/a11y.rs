//! Whether a screen reader runs, and speaking to it (docs/accessibility.md).
//!
//! **The sign.** The accessibility bus's registry says it: `org.a11y.Bus` on the *session* bus, object `/org/a11y/bus`, interface
//! `org.a11y.Status`, property `ScreenReaderEnabled` (Orca turns it on, and GNOME's "Screen Reader" switch too). It is asked once at the
//! start and then heard by `PropertiesChanged`, in a thread of its own that the loop never waits for: [`Hub::screen_reader`] is an atomic.
//! No session bus, no `org.a11y.Bus` (nobody owns the name: it is not started to be asked), no property: `false`, and the thread ends or
//! waits for the name to appear (`NameOwnerChanged`).
//!
//! **Speaking.** With the setting `with_screen_reader` on, a suggestion that has stood for 0.7 s is said through Orca's remote controller,
//! `org.gnome.Orca.Service.PresentMessage` on `/org/gnome/Orca/Service` (Orca 49 and later), which queues it with Orca's own speech. Where
//! Orca is not there (another screen reader, an older Orca) nothing is said and nothing fails.

use crate::hub::Hub;
use futures_lite::StreamExt;
use futures_lite::future::or;
use std::collections::HashMap;
use std::sync::Arc;
use zbus::message::Type;
use zbus::wire::{OwnedVariant as OwnedValue, Variant as Value};
use zbus::{Connection, MatchRule, MessageStream};

pub const BUS: &str = "org.a11y.Bus";
pub const PATH: &str = "/org/a11y/bus";
pub const STATUS: &str = "org.a11y.Status";
pub const PROPERTY: &str = "ScreenReaderEnabled";

pub const ORCA: &str = "org.gnome.Orca.Service";
pub const ORCA_PATH: &str = "/org/gnome/Orca/Service";

const DBUS: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const PROPERTIES: &str = "org.freedesktop.DBus.Properties";

/// What a `PropertiesChanged` (interface, changed properties) says about the screen reader: `Some(on)` when it is `org.a11y.Status`
/// and names the property, else `None`.
pub fn enabled_in(interface: &str, changed: &HashMap<String, OwnedValue>) -> Option<bool> {
    if interface != STATUS {
        return None;
    }
    as_bool(changed.get(PROPERTY)?)
}

/// A boolean, also when a service sent it as a variant in a variant.
fn as_bool(mut v: &Value) -> Option<bool> {
    while let Value::Variant(inner) = v {
        v = inner;
    }
    match v {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

enum Got {
    Owner,
    Changed(Option<bool>),
    Say(String),
    End,
}

/// Whether anyone owns `name` on the session bus.
async fn owned(conn: &Connection, name: &str) -> bool {
    let Ok(reply) = conn.call_method(Some(DBUS), DBUS_PATH, Some(DBUS), "NameHasOwner", &(name,)).await else { return false };
    reply.body().deserialize::<bool>().unwrap_or(false)
}

/// The property now, `false` for anything that is not an answer of `true`: the name has no owner, the property is missing, or it fails.
async fn read(conn: &Connection) -> bool {
    if !owned(conn, BUS).await {
        return false;
    }
    let Ok(reply) = conn.call_method(Some(BUS), PATH, Some(PROPERTIES), "Get", &(STATUS, PROPERTY)).await else { return false };
    match reply.body().deserialize::<OwnedValue>() {
        Ok(v) => as_bool(&v) == Some(true),
        Err(_) => false,
    }
}

async fn present(conn: &Connection, text: &str) {
    if owned(conn, ORCA).await {
        let _ = conn.call_method(Some(ORCA), ORCA_PATH, Some(ORCA), "PresentMessage", &(text,)).await;
    }
}

fn rules() -> Result<(MatchRule<'static>, MatchRule<'static>), zbus::Error> {
    let owner = MatchRule::builder().msg_type(Type::Signal).sender(DBUS).interface(DBUS).member("NameOwnerChanged").add_arg(BUS).build()?;
    let changed =
        MatchRule::builder().msg_type(Type::Signal).sender(BUS).path(PATH).interface(PROPERTIES).member("PropertiesChanged").build()?;
    Ok((owner, changed))
}

/// Follows the sign for as long as the hub lives, and says what the loop sends to `speech`.
async fn watch(hub: Arc<Hub>, speech: async_channel::Receiver<String>) {
    // No session bus: the sign stays false, and so does everything that depends on it.
    let Ok(conn) = Connection::session().await else { return };
    let Ok((owner_rule, change_rule)) = rules() else { return };
    let Ok(mut owners) = MessageStream::for_match_rule(owner_rule, &conn, None).await else { return };
    let Ok(mut changes) = MessageStream::for_match_rule(change_rule, &conn, None).await else { return };
    hub.set_screen_reader(read(&conn).await);
    loop {
        let owner = async {
            match owners.next().await {
                Some(_) => Got::Owner,
                None => Got::End,
            }
        };
        let change = async {
            match changes.next().await {
                Some(Ok(m)) => match m.body().deserialize::<(String, HashMap<String, OwnedValue>, Vec<String>)>() {
                    Ok((interface, changed, _)) => Got::Changed(enabled_in(&interface, &changed)),
                    Err(_) => Got::Owner,
                },
                Some(Err(_)) => Got::Owner,
                None => Got::End,
            }
        };
        let said = async {
            match speech.recv().await {
                Ok(t) => Got::Say(t),
                Err(_) => Got::End,
            }
        };
        match or(or(owner, change), said).await {
            Got::Owner => hub.set_screen_reader(read(&conn).await),
            Got::Changed(Some(on)) => hub.set_screen_reader(on),
            // Another property of the interface, or of another one: nothing changed for us.
            Got::Changed(None) => {}
            Got::Say(t) => present(&conn, &t).await,
            Got::End => return,
        }
    }
}

/// Asks once, now: whether a screen reader runs. Connects to the session bus, asks, and goes; `false` for anything that is not a yes (no
/// bus, nobody owns `org.a11y.Bus`, no property). For `grayling-ibus status --json`; the engine itself follows the sign with [`start`].
pub fn running_now() -> bool {
    zbus::block_on(async {
        match Connection::session().await {
            Ok(conn) => read(&conn).await,
            Err(_) => false,
        }
    })
}

/// Starts the watcher (a thread that waits for nothing and is never waited for), and gives the hub the way to speak.
pub fn start(hub: &Arc<Hub>) {
    let (tx, rx) = async_channel::unbounded::<String>();
    hub.set_speaker(tx);
    let hub = hub.clone();
    let _ = std::thread::Builder::new().name("grayling-a11y".into()).spawn(move || zbus::block_on(watch(hub, rx)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_property_of_the_status_interface_counts() {
        let v = |b: bool| OwnedValue::try_from(Value::Bool(b)).unwrap();
        let mut m: HashMap<String, OwnedValue> = HashMap::new();
        assert_eq!(enabled_in(STATUS, &m), None);
        m.insert(PROPERTY.into(), v(true));
        assert_eq!(enabled_in(STATUS, &m), Some(true));
        assert_eq!(enabled_in("org.a11y.Other", &m), None);
        m.insert(PROPERTY.into(), v(false));
        assert_eq!(enabled_in(STATUS, &m), Some(false));
        m.clear();
        m.insert("IsEnabled".into(), v(true));
        assert_eq!(enabled_in(STATUS, &m), None);
        // A variant inside a variant, as some services send it.
        m.insert(PROPERTY.into(), OwnedValue::try_from(Value::new(Value::Bool(true))).unwrap());
        assert_eq!(enabled_in(STATUS, &m), Some(true));
    }
}
