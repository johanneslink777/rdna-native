use anyhow::{Result, ensure};
use eframe::egui::{self, Key};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const PC: &str = include_str!("../../../crates/larp-hle/src/modules/gameinput/pc.ini");

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Device {
    Auto,
    Keyboard,
    Controller,
}

impl Device {
    pub fn mode(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Keyboard => "mnk",
            Self::Controller => "pad",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Center {
    Auto,
    Off,
    Stock,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Controls {
    pub device: Device,
    pub sensitivity: f32,
    pub ads: f32,
    pub invert: bool,
    pub reverse: bool,
    pub center: Center,
    pub direct: bool,
    pub scope: bool,
    pub bindings: BTreeMap<String, String>,
}

impl Default for Controls {
    fn default() -> Self {
        Self {
            device: Device::Auto,
            sensitivity: 1.,
            ads: 1.,
            invert: false,
            reverse: false,
            center: Center::Auto,
            direct: true,
            scope: true,
            bindings: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Action(pub &'static str, pub &'static str, pub u8);
const FOOT: u8 = 1;
const DRIVE: u8 = 2;
const BOTH: u8 = 3;
pub const ACTIONS: &[Action] = &[
    Action("move_up", "Forward / accelerate", BOTH),
    Action("move_down", "Back / brake & reverse", BOTH),
    Action("move_left", "Left / steer left", BOTH),
    Action("move_right", "Right / steer right", BOTH),
    Action("enter_vehicle", "Enter / exit vehicle", BOTH),
    Action("crouch", "Sprint", FOOT),
    Action("sprint", "Jump / climb", FOOT),
    Action("jump", "Reload / melee", BOTH),
    Action("cover", "Take cover", BOTH),
    Action("reload", "Stealth / crouch", FOOT),
    Action("aim_key", "Aim / driving look sensitivity", BOTH),
    Action("shoot_key", "Shoot / drive-by fire", BOTH),
    Action("weapon_wheel", "Weapon wheel", BOTH),
    Action("camera_toggle", "Change perspective", BOTH),
    Action("dpad_down", "Character selection", BOTH),
    Action("dpad_up", "Phone", BOTH),
    Action("menu", "Pause menu", BOTH),
    Action("view", "Map / view", BOTH),
    Action("look_behind", "Look behind", BOTH),
    Action("interact", "Interact", FOOT),
    Action("right_stick_mouse", "Puzzle stick", BOTH),
    Action("handbrake", "Handbrake", DRIVE),
    Action("horn", "Horn", DRIVE),
    Action("headlights", "Headlights", DRIVE),
];

fn valid(key: &str) -> bool {
    (key.len() == 1 && key.as_bytes()[0].is_ascii_uppercase())
        || (key.len() == 1 && key.as_bytes()[0].is_ascii_digit())
        || matches!(
            key,
            "UP" | "SPACE"
                | "LSHIFT"
                | "LCTRL"
                | "LALT"
                | "ESC"
                | "TAB"
                | "MOUSE1"
                | "MOUSE2"
                | "MOUSE3"
                | "HOME"
                | "END"
                | "INSERT"
                | "DELETE"
        )
}

impl Controls {
    pub fn key(&self, name: &str) -> &str {
        self.bindings
            .get(name)
            .map(String::as_str)
            .unwrap_or_else(|| {
                PC.lines()
                    .filter_map(|s| s.split_once(" = "))
                    .find(|(k, _)| *k == name)
                    .unwrap()
                    .1
                    .split(',')
                    .next()
                    .unwrap()
            })
    }

    pub fn conflicts(&self) -> Vec<String> {
        let mut errors = vec![];
        for (i, &Action(name, label, context)) in ACTIONS.iter().enumerate() {
            let k = self.key(name);
            if !valid(k)
                || (k.starts_with("MOUSE") && !matches!(name, "shoot_key" | "aim_key"))
                || (context & DRIVE != 0 && matches!(k, "LSHIFT" | "LCTRL"))
            {
                errors.push(format!(
                    "{k} unavailable for {label}. Shift and Ctrl lean while driving."
                ))
            }
            for &Action(other, caption, ctx) in &ACTIONS[..i] {
                if ctx & context != 0 && k == self.key(other) {
                    errors.push(format!("{k} is assigned to both {caption} and {label}"));
                }
            }
        }
        errors
    }

    pub fn ini(&self) -> Result<String> {
        ensure!(
            (0.05..=5.).contains(&self.sensitivity) && (0.1..=2.).contains(&self.ads),
            "Check mouse sensitivity in Controls"
        );
        ensure!(
            self.bindings
                .keys()
                .all(|k| ACTIONS.iter().any(|a| a.0 == k)),
            "Unknown action in Controls. Reset the PC profile."
        );
        if let Some(error) = self.conflicts().first() {
            anyhow::bail!("Controls · {error}")
        }
        let mut text = String::new();
        for line in PC.lines() {
            if let Some((name, _)) = line.split_once(" = ")
                && let Some(key) = self.bindings.get(name)
            {
                let extra = if name == "dpad_down" { ", DOWN" } else { "" };
                text.push_str(&format!("{name} = {key}{extra}\n"));
            } else {
                text.push_str(line);
                text.push('\n');
            }
        }
        let center = match self.center {
            Center::Auto => "auto",
            Center::Off => "0",
            Center::Stock => "1",
        };
        text.push_str(&format!("sensitivity = {}\nads_sensitivity = {}\ninvert_y = {}\nwheel_invert = {}\nscroll_scope_zoom = {}\nmouse_camera = {}\nvehicle_auto_center = {center}\n",
            self.sensitivity,self.ads,self.invert as u8,self.reverse as u8,self.scope as u8,if self.direct{"direct"}else{"stick"}));
        Ok(text)
    }
}

// Read only events delivered to the launcher's focused egui viewport.
pub fn captured(ui: &egui::Ui, mouse: bool) -> Option<String> {
    ui.input(|input| {
        if !input.focused {
            return None;
        }
        for e in &input.events {
            if let egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                repeat: false,
                ..
            } = e
            {
                let k = physical_key.unwrap_or(*key);
                return Some(match k {
                    Key::ArrowUp => "UP".into(),
                    Key::Escape => "ESC".into(),
                    _ => k.name().to_ascii_uppercase(),
                });
            }
            if mouse
                && let egui::Event::PointerButton {
                    button,
                    pressed: true,
                    ..
                } = e
            {
                return Some(format!("MOUSE{}", *button as usize + 1));
            }
        }
        let m = input.modifiers;
        if m.shift {
            Some("LSHIFT".into())
        } else if m.ctrl {
            Some("LCTRL".into())
        } else if m.alt {
            Some("LALT".into())
        } else {
            None
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_and_conflicts() {
        let mut c = Controls::default();
        assert!(c.ini().unwrap().contains("keyboard_driving = 1"));
        c.bindings.insert("horn".into(), "F".into());
        assert!(c.ini().is_err());
        c.bindings.insert("horn".into(), "G".into());
        assert!(c.ini().unwrap().contains("horn = G"));
        c.bindings.insert("horn".into(), "G\nmenu = A".into());
        assert!(c.ini().is_err());
    }
}
