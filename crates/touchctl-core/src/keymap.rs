//! QtScrcpy keymap JSON.
//!
//! The file shape is the one `KeyMap::loadKeyMap` reads: `switchKey`,
//! optional `mouseMoveMap` (`startPos`, `speedRatio` or `speedRatioX` /
//! `speedRatioY`, optional `smallEyes`), and `keyMapNodes` of type
//! `KMT_CLICK`, `KMT_CLICK_TWICE`, `KMT_CLICK_MULTI`, `KMT_STEER_WHEEL`,
//! `KMT_DRAG`, `KMT_ANDROID_KEY`. A bad node is skipped. A bad document
//! (no `switchKey`, broken `mouseMoveMap`) is refused.
//!
//! Positions are fractions of the video frame, origin top-left.

use crate::binding::{parse_qt_binding, Binding};
use serde_json::{Map, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RelPos {
    pub x: f32,
    pub y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DelayClick {
    pub delay_ms: u32,
    pub pos: RelPos,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MouseMoveMap {
    pub start: RelPos,
    pub speed_x: f32,
    pub speed_y: f32,
    pub small_eyes: Option<(Binding, RelPos)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SteerWheel {
    pub center: RelPos,
    pub left: Binding,
    pub right: Binding,
    pub up: Binding,
    pub down: Binding,
    pub left_offset: f32,
    pub right_offset: f32,
    pub up_offset: f32,
    pub down_offset: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MapNode {
    Click {
        pos: RelPos,
        switch_map: bool,
        android_key: u32,
    },
    ClickTwice {
        pos: RelPos,
        android_key: u32,
    },
    ClickMulti {
        clicks: Vec<DelayClick>,
    },
    Steer(SteerWheel),
    Drag {
        start: RelPos,
        end: RelPos,
        start_delay_ms: u32,
        /// 0 = slowest, 1 = fastest. Same range as QtScrcpy.
        speed: f32,
    },
    AndroidKey {
        keycode: u32,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyMap {
    pub switch_key: Binding,
    pub mouse_move: Option<MouseMoveMap>,
    nodes: Vec<MapNode>,
    /// Last node wins when one key is listed twice, matching Qt's reverse map.
    index: HashMap<Binding, usize>,
}

impl KeyMap {
    pub fn parse(json: &str) -> Result<Self, String> {
        let root: Value = serde_json::from_str(json).map_err(|err| format!("json: {err}"))?;
        let root = root.as_object().ok_or("json: document is not an object")?;
        let switch_name = req_str(root, "switchKey")?;
        let switch_key = parse_qt_binding(switch_name)
            .ok_or_else(|| format!("json: switchKey invalid ({switch_name})"))?;

        let mouse_move = if root.contains_key("mouseMoveMap") {
            Some(parse_mouse_move(req_obj(root, "mouseMoveMap")?)?)
        } else {
            None
        };

        let mut nodes = Vec::new();
        let mut index = HashMap::new();
        if let Some(arr) = root.get("keyMapNodes").and_then(Value::as_array) {
            for item in arr {
                let Some(node) = item.as_object() else {
                    continue;
                };
                let Some((bindings, parsed)) = parse_node(node) else {
                    continue;
                };
                let idx = nodes.len();
                nodes.push(parsed);
                for binding in bindings {
                    index.insert(binding, idx);
                }
            }
        }

        Ok(Self {
            switch_key,
            mouse_move,
            nodes,
            index,
        })
    }

    pub fn node(&self, binding: Binding) -> Option<&MapNode> {
        self.index.get(&binding).map(|idx| &self.nodes[*idx])
    }
}

fn parse_node(node: &Map<String, Value>) -> Option<(Vec<Binding>, MapNode)> {
    let kind = node.get("type").and_then(Value::as_str)?;
    match kind {
        "KMT_CLICK" => {
            if !node.get("switchMap").is_some_and(Value::is_boolean) {
                return None;
            }
            let binding = binding_of(node, "key")?;
            let pos = pos_of(node, "pos")?;
            Some((
                vec![binding],
                MapNode::Click {
                    pos,
                    switch_map: node
                        .get("switchMap")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    android_key: optional_u32(node, "androidKey").unwrap_or(0),
                },
            ))
        }
        "KMT_CLICK_TWICE" => {
            let binding = binding_of(node, "key")?;
            let pos = pos_of(node, "pos")?;
            Some((
                vec![binding],
                MapNode::ClickTwice {
                    pos,
                    android_key: optional_u32(node, "androidKey").unwrap_or(0),
                },
            ))
        }
        "KMT_CLICK_MULTI" => {
            let binding = binding_of(node, "key")?;
            let clicks = click_nodes(node)?;
            Some((vec![binding], MapNode::ClickMulti { clicks }))
        }
        "KMT_STEER_WHEEL" => {
            let wheel = SteerWheel {
                center: pos_of(node, "centerPos")?,
                left: binding_of(node, "leftKey")?,
                right: binding_of(node, "rightKey")?,
                up: binding_of(node, "upKey")?,
                down: binding_of(node, "downKey")?,
                left_offset: req_f32(node, "leftOffset")?,
                right_offset: req_f32(node, "rightOffset")?,
                up_offset: req_f32(node, "upOffset")?,
                down_offset: req_f32(node, "downOffset")?,
            };
            let bindings = vec![wheel.left, wheel.right, wheel.up, wheel.down];
            Some((bindings, MapNode::Steer(wheel)))
        }
        "KMT_DRAG" => {
            let binding = binding_of(node, "key")?;
            Some((
                vec![binding],
                MapNode::Drag {
                    start: pos_of(node, "startPos")?,
                    end: pos_of(node, "endPos")?,
                    start_delay_ms: optional_u32(node, "startDelay").unwrap_or(0),
                    speed: optional_f32(node, "dragSpeed")
                        .unwrap_or(1.0)
                        .clamp(0.0, 1.0),
                },
            ))
        }
        "KMT_ANDROID_KEY" => {
            let binding = binding_of(node, "key")?;
            let keycode = req_u32(node, "androidKey")?;
            Some((vec![binding], MapNode::AndroidKey { keycode }))
        }
        _ => None,
    }
}

fn parse_mouse_move(node: &Map<String, Value>) -> Result<MouseMoveMap, String> {
    let mut speed_x = 1.0f32;
    let mut speed_y = 1.0f32;
    let mut any = false;
    if let Some(ratio) = optional_f32(node, "speedRatio") {
        speed_x = ratio;
        speed_y = ratio / 2.25;
        any = true;
    }
    if let Some(x) = optional_f32(node, "speedRatioX") {
        speed_x = x;
        any = true;
    }
    if let Some(y) = optional_f32(node, "speedRatioY") {
        speed_y = y;
        any = true;
    }
    if !any {
        return Err("json: speedRatio setting is missing in mouseMoveMap".into());
    }
    if speed_x < 0.001 || speed_y < 0.001 {
        return Err("json: minimum speedRatio is 0.001".into());
    }
    let start = pos_of(node, "startPos").ok_or("json: mouseMoveMap missing startPos")?;
    let small_eyes = match node.get("smallEyes") {
        None => None,
        Some(value) => {
            let eyes = value
                .as_object()
                .ok_or("json: smallEyes is not an object")?;
            let kind = eyes
                .get("type")
                .and_then(Value::as_str)
                .ok_or("json: smallEyes missing type")?;
            if kind != "KMT_CLICK" {
                return Err("json: smallEyes only supports KMT_CLICK".into());
            }
            if !eyes.get("switchMap").is_some_and(Value::is_boolean) {
                return Err("json: smallEyes node format error".into());
            }
            let binding = binding_of(eyes, "key").ok_or("json: smallEyes invalid key")?;
            let pos = pos_of(eyes, "pos").ok_or("json: smallEyes missing pos")?;
            Some((binding, pos))
        }
    };
    Ok(MouseMoveMap {
        start,
        speed_x,
        speed_y,
        small_eyes,
    })
}

fn click_nodes(node: &Map<String, Value>) -> Option<Vec<DelayClick>> {
    let arr = node.get("clickNodes")?.as_array()?;
    if arr.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for item in arr.iter().take(50) {
        let obj = item.as_object()?;
        let delay = req_u32(obj, "delay")?;
        let pos = pos_of(obj, "pos")?;
        out.push(DelayClick {
            delay_ms: delay,
            pos,
        });
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn binding_of(node: &Map<String, Value>, name: &str) -> Option<Binding> {
    parse_qt_binding(node.get(name)?.as_str()?)
}

fn pos_of(node: &Map<String, Value>, name: &str) -> Option<RelPos> {
    let pos = node.get(name)?.as_object()?;
    Some(RelPos {
        x: num(pos.get("x")?)? as f32,
        y: num(pos.get("y")?)? as f32,
    })
}

fn req_str<'a>(node: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    node.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("json: missing {name}"))
}

fn req_obj<'a>(node: &'a Map<String, Value>, name: &str) -> Result<&'a Map<String, Value>, String> {
    node.get(name)
        .and_then(Value::as_object)
        .ok_or_else(|| format!("json: missing {name}"))
}

fn num(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_i64().map(|v| v as f64))
}

fn optional_f32(node: &Map<String, Value>, name: &str) -> Option<f32> {
    num(node.get(name)?).map(|v| v as f32)
}

fn req_f32(node: &Map<String, Value>, name: &str) -> Option<f32> {
    optional_f32(node, name)
}

fn optional_u32(node: &Map<String, Value>, name: &str) -> Option<u32> {
    let value = num(node.get(name)?)?;
    if value < 0.0 {
        return None;
    }
    Some(value.round() as u32)
}

fn req_u32(node: &Map<String, Value>, name: &str) -> Option<u32> {
    optional_u32(node, name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binding::{HostKey, MouseButton};

    #[test]
    fn parses_click_drag_and_switch_key() {
        let map = KeyMap::parse(
            r#"{
                "switchKey": "Key_QuoteLeft",
                "keyMapNodes": [
                    {
                        "type": "KMT_CLICK",
                        "key": "Key_Space",
                        "pos": { "x": 0.5, "y": 0.5 },
                        "switchMap": false
                    },
                    {
                        "type": "KMT_DRAG",
                        "key": "Key_Up",
                        "startPos": { "x": 0.5, "y": 0.7 },
                        "endPos": { "x": 0.5, "y": 0.3 }
                    },
                    { "type": "KMT_NOPE", "key": "Key_Z" }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(map.switch_key, Binding::Key(HostKey::QuoteLeft));
        assert!(matches!(
            map.node(Binding::Key(HostKey::Space)),
            Some(MapNode::Click {
                switch_map: false,
                ..
            })
        ));
        assert!(matches!(
            map.node(Binding::Key(HostKey::Up)),
            Some(MapNode::Drag { speed: s, .. }) if (*s - 1.0).abs() < f32::EPSILON
        ));
        assert!(map.node(Binding::Key(HostKey::Z)).is_none());
    }

    #[test]
    fn parses_steer_mouse_move_multi_and_android_key() {
        let map = KeyMap::parse(
            r#"{
                "switchKey": "RightButton",
                "mouseMoveMap": {
                    "startPos": { "x": 0.57, "y": 0.26 },
                    "speedRatio": 3.25,
                    "smallEyes": {
                        "type": "KMT_CLICK",
                        "key": "Key_Alt",
                        "pos": { "x": 0.8, "y": 0.31 },
                        "switchMap": false
                    }
                },
                "keyMapNodes": [
                    {
                        "type": "KMT_STEER_WHEEL",
                        "centerPos": { "x": 0.16, "y": 0.75 },
                        "leftOffset": 0.1, "rightOffset": 0.1,
                        "upOffset": 0.1, "downOffset": 0.1,
                        "leftKey": "Key_A", "rightKey": "Key_D",
                        "upKey": "Key_W", "downKey": "Key_S"
                    },
                    {
                        "type": "KMT_CLICK_TWICE",
                        "key": "Key_C",
                        "pos": { "x": 0.2, "y": 0.8 }
                    },
                    {
                        "type": "KMT_CLICK_MULTI",
                        "key": "Key_Space",
                        "clickNodes": [
                            { "delay": 0, "pos": { "x": 0.5, "y": 0.5 } },
                            { "delay": 500, "pos": { "x": 0.8, "y": 0.8 } }
                        ]
                    },
                    {
                        "type": "KMT_ANDROID_KEY",
                        "key": "Key_H",
                        "androidKey": 3
                    },
                    {
                        "type": "KMT_CLICK",
                        "key": "LeftButton",
                        "pos": { "x": 0.4, "y": 0.6 },
                        "switchMap": true
                    }
                ]
            }"#,
        )
        .unwrap();
        assert_eq!(map.switch_key, Binding::Mouse(MouseButton::Right));
        let aim = map.mouse_move.as_ref().unwrap();
        assert!((aim.speed_x - 3.25).abs() < 1e-4);
        assert!((aim.speed_y - 3.25 / 2.25).abs() < 1e-4);
        assert_eq!(aim.small_eyes.unwrap().0, Binding::Key(HostKey::Alt));
        assert!(matches!(
            map.node(Binding::Key(HostKey::W)),
            Some(MapNode::Steer(_))
        ));
        assert!(matches!(
            map.node(Binding::Key(HostKey::A)),
            Some(MapNode::Steer(_))
        ));
        assert!(matches!(
            map.node(Binding::Key(HostKey::Space)),
            Some(MapNode::ClickMulti { clicks }) if clicks.len() == 2 && clicks[1].delay_ms == 500
        ));
        assert!(matches!(
            map.node(Binding::Key(HostKey::H)),
            Some(MapNode::AndroidKey { keycode: 3 })
        ));
        assert!(matches!(
            map.node(Binding::Mouse(MouseButton::Left)),
            Some(MapNode::Click {
                switch_map: true,
                ..
            })
        ));
    }

    #[test]
    fn individual_speed_ratios_override_the_shared_one() {
        let map = KeyMap::parse(
            r#"{
                "switchKey": "Key_QuoteLeft",
                "mouseMoveMap": {
                    "startPos": { "x": 0.5, "y": 0.5 },
                    "speedRatio": 2.0,
                    "speedRatioX": 4.0,
                    "speedRatioY": 1.5
                }
            }"#,
        )
        .unwrap();
        let aim = map.mouse_move.unwrap();
        assert!((aim.speed_x - 4.0).abs() < 1e-4);
        assert!((aim.speed_y - 1.5).abs() < 1e-4);
    }

    #[test]
    fn missing_switch_key_is_an_error() {
        assert!(KeyMap::parse(r#"{ "keyMapNodes": [] }"#).is_err());
    }

    #[test]
    fn click_without_switch_map_is_skipped() {
        let map = KeyMap::parse(
            r#"{
                "switchKey": "Key_QuoteLeft",
                "keyMapNodes": [
                    { "type": "KMT_CLICK", "key": "Key_A", "pos": { "x": 0.1, "y": 0.2 } }
                ]
            }"#,
        )
        .unwrap();
        assert!(map.node(Binding::Key(HostKey::A)).is_none());
    }
}
