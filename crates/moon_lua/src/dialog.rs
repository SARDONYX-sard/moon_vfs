//! `ctx.ui.ask`, `ctx.ui.confirm` and `ctx.ui.choose`: dialogs the GUI draws for a plugin.
//! The call waits on the plugin thread for the answer; the time budget stops while the user
//! reads, so a dialog left open does not kill the plugin.

use std::{cell::Cell, rc::Rc};

use crossbeam_channel::Sender;
use mlua::{Lua, Table, Value as LuaValue};

use crate::{
    Message,
    api::bind,
    manifest::{self, Field, Values},
    sandbox,
};

/// What a dialog asks.
#[derive(Debug, Clone, PartialEq)]
pub enum AskKind {
    /// A form of fields, as the plugin settings are; answered with [`Answer::Values`].
    Fields(Vec<Field>),
    /// Yes or no; answered with [`Answer::Yes`] or cancelled.
    Confirm(String),
    /// One of `choices`; answered with [`Answer::Choice`].
    Choose { text: String, choices: Vec<String>, submit: Option<String> },
}

/// The user's answer; `None` (or a dropped [`Ask`]) is a cancel.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Values(Values),
    Yes,
    /// The index into the choices.
    Choice(usize),
}

/// A dialog a plugin waits on. Answer it with [`Ask::answer`]; dropping it cancels.
#[derive(Debug)]
pub struct Ask {
    /// The plugin's id.
    pub plugin: String,
    pub title: String,
    pub kind: AskKind,
    reply: Sender<Option<Answer>>,
}

impl Ask {
    pub fn answer(self, answer: Option<Answer>) {
        let _ = self.reply.send(answer);
    }
}

// The reply channel is not part of what a dialog is: two asks are equal by their content.
impl PartialEq for Ask {
    fn eq(&self, other: &Self) -> bool {
        (&self.plugin, &self.title, &self.kind) == (&other.plugin, &other.title, &other.kind)
    }
}

/// Who speaks to the user during the running call (Lua app data, set per call).
pub(crate) struct Asker {
    pub(crate) plugin: String,
    pub(crate) notify: Rc<dyn Fn(Message)>,
    /// A line with a spinner shows: it ends with the call.
    pub(crate) busy: Cell<bool>,
}

/// Send the dialog and wait for the answer, with the budget paused.
fn ask(lua: &Lua, title: &str, kind: AskKind) -> Option<Answer> {
    // `@key` texts in the UI language. A choose answer is an index, so its choices can be
    // shown translated; a form's choice values are what the plugin gets back, so they stay.
    let tr = |s: &str| crate::locale::label(lua, s);
    let title = tr(title);
    let kind = match kind {
        AskKind::Fields(fields) => {
            AskKind::Fields(fields.into_iter().map(|f| Field { label: tr(&f.label), ..f }).collect())
        }
        AskKind::Confirm(text) => AskKind::Confirm(tr(&text)),
        AskKind::Choose { text, choices, submit } => AskKind::Choose {
            text: tr(&text),
            choices: choices.iter().map(|c| tr(c)).collect(),
            submit: submit.map(|s| tr(&s)),
        },
    };
    let (reply, answer) = crossbeam_channel::bounded(1);
    {
        let asker = lua.app_data_ref::<Asker>()?;
        let ask = Ask { plugin: asker.plugin.clone(), title, kind, reply };
        (asker.notify)(Message::Ask(Box::new(ask)));
    }
    sandbox::paused(lua, || answer.recv().ok().flatten())
}

/// `{ title = ..., text = ... }` or just the text.
fn title_and_text(arg: &LuaValue) -> mlua::Result<(String, String)> {
    match arg {
        LuaValue::String(s) => Ok((String::new(), s.to_str()?.to_owned())),
        LuaValue::Table(t) => Ok((text(t, "title")?, text(t, "text")?)),
        other => Err(mlua::Error::runtime(format!("expected a text or a table, got a {}", other.type_name()))),
    }
}

fn text(t: &Table, key: &str) -> mlua::Result<String> {
    t.get::<Option<String>>(key).map(Option::unwrap_or_default)
}

/// Add `ask`, `confirm` and `choose` to `ctx.ui`.
pub(crate) fn add(lua: &Lua, ui: &Table) -> mlua::Result<()> {
    bind::function(lua, ui, "moon.Ui", "ask", |lua, t: Table| {
        let fields = manifest::fields(t.get("fields")?)?;
        let defaults: Values = fields.iter().map(|f| (f.id.clone(), f.default.clone())).collect();
        let Some(Answer::Values(mut values)) = ask(lua, &text(&t, "title")?, AskKind::Fields(fields)) else {
            return Ok(None);
        };
        let out = lua.create_table()?;
        // A field the GUI left out keeps its default: the plugin always gets every id.
        for (id, default) in defaults {
            let value = values.remove(&id).unwrap_or(default);
            out.set(id, value.to_lua(lua)?)?;
        }
        Ok(Some(out))
    })?;
    bind::function(lua, ui, "moon.Ui", "confirm", |lua, arg: LuaValue| {
        let (title, text) = title_and_text(&arg)?;
        Ok(matches!(ask(lua, &title, AskKind::Confirm(text)), Some(Answer::Yes)))
    })?;
    bind::function(lua, ui, "moon.Ui", "choose", |lua, t: Table| {
        let choices: Vec<String> = t.get::<Option<Vec<String>>>("choices")?.unwrap_or_default();
        if choices.is_empty() {
            return Err(mlua::Error::runtime("choose: no choices"));
        }
        let kind = AskKind::Choose { text: text(&t, "text")?, choices: choices.clone(), submit: t.get("submit")? };
        match ask(lua, &text(&t, "title")?, kind) {
            // Lua counts from 1; the text comes along so the plugin need not look it up.
            Some(Answer::Choice(i)) if i < choices.len() => Ok((Some(i.saturating_add(1)), Some(choices[i].clone()))),
            _ => Ok((None, None)),
        }
    })
}
