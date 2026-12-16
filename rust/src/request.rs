//! request.rs - what Claude asks for: a tool's name and arguments, as one typed value.
//!
//! mcp.rs has already checked the arguments against tools.json, so nothing can be
//! missing or of the wrong kind here. Everything after this works with `Request`
//! and never looks at names or JSON again.

use serde_json::{Map, Value};

use crate::{record, wait};

/// A point in a window, in pixels from its top-left corner.
pub type Point = (i64, i64);

#[derive(Debug, PartialEq)]
pub enum Request {
    ListWindows,
    ListPrograms,
    StartProgram(Start),
    StopProgram(u64),
    /// Something with the window of this number.
    Window(i64, Action),
}

#[derive(Debug, PartialEq)]
pub struct Start {
    pub program: String,
    pub folder: String,
    pub arguments: Vec<String>,
    /// For the user's own copy ("Open on my screen").
    pub play_arguments: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum Action {
    Look,
    Wait(wait::Wish),
    Record(record::Wish),
    Click {
        at: Point,
        right: bool,
        double: bool,
    },
    TypeText {
        text: String,
        at: Option<Point>,
        replace_all: bool,
    },
    PressKeys {
        keys: String,
        at: Option<Point>,
    },
    HoldKeys {
        keys: String,
        seconds: f64,
    },
    Scroll {
        at: Point,
        down: bool,
        amount: i64,
    },
    MoveMouse {
        at: Point,
    },
    Drag {
        from: Point,
        to: Point,
        right: bool,
        seconds: f64,
    },
    MoveToAgentScreen,
    MoveBack,
}

/// The arguments, with what counts if one was left out.
struct Arguments<'a>(&'a Map<String, Value>);

impl Arguments<'_> {
    fn number(&self, key: &str) -> Option<i64> {
        self.0.get(key).and_then(Value::as_i64)
    }

    fn real(&self, key: &str) -> Option<f64> {
        self.0.get(key).and_then(Value::as_f64)
    }

    fn text(&self, key: &str) -> String {
        let text = self.0.get(key).and_then(Value::as_str);
        text.unwrap_or_default().to_string()
    }

    fn is(&self, key: &str, text: &str) -> bool {
        self.0.get(key).and_then(Value::as_str) == Some(text)
    }

    fn yes(&self, key: &str) -> bool {
        self.0.get(key).and_then(Value::as_bool).unwrap_or(false)
    }

    fn texts(&self, key: &str) -> Option<Vec<String>> {
        let list = self.0.get(key)?.as_array()?;
        let texts = list.iter().filter_map(Value::as_str);
        Some(texts.map(String::from).collect())
    }

    fn point(&self, x: &str, y: &str) -> Point {
        (self.number(x).unwrap_or(0), self.number(y).unwrap_or(0))
    }

    /// Both x and y, or neither.
    fn optional_point(&self) -> Option<Point> {
        Some((self.number("x")?, self.number("y")?))
    }

    fn part(&self) -> [Option<i64>; 4] {
        ["x", "y", "width", "height"].map(|key| self.number(key))
    }
}

impl Request {
    /// None: there is no such tool.
    pub fn read(tool: &str, arguments: &Map<String, Value>) -> Option<Request> {
        let given = Arguments(arguments);
        Some(match tool {
            "list_windows" => Request::ListWindows,
            "list_programs" => Request::ListPrograms,
            "start_program" => {
                let arguments = given.texts("arguments").unwrap_or_default();
                let play_arguments = given.texts("play_arguments");
                Request::StartProgram(Start {
                    program: given.text("program"),
                    folder: given.text("folder"),
                    play_arguments: play_arguments.unwrap_or_else(|| arguments.clone()),
                    arguments,
                })
            }
            "stop_program" => {
                let id = given.number("program_id").unwrap_or(0);
                Request::StopProgram(id.try_into().unwrap_or(0)) // (no program has the number 0)
            }
            _ => {
                let window = given.number("window_id").unwrap_or(0);
                Request::Window(window, Action::read(tool, &given)?)
            }
        })
    }
}

impl Action {
    fn read(tool: &str, given: &Arguments) -> Option<Action> {
        let at = given.point("x", "y");
        let right = given.is("button", "right");
        Some(match tool {
            "screenshot_window" => Action::Look,
            "wait_for_change" => Action::Wait(wait::Wish {
                until_still: given.is("until", "still"),
                seconds: given.real("seconds").unwrap_or(wait::DEFAULT_SECONDS),
                part: given.part(),
            }),
            "record_window" => Action::Record(record::Wish {
                seconds: given.real("seconds").unwrap_or(record::DEFAULT_SECONDS),
                pictures: given.number("pictures").unwrap_or(record::DEFAULT_PICTURES),
                part: given.part(),
                keys: Some(given.text("keys")).filter(|keys| !keys.trim().is_empty()),
                keys_seconds: given
                    .real("keys_seconds")
                    .unwrap_or(record::DEFAULT_KEYS_SECONDS),
            }),
            "click" => Action::Click {
                at,
                right,
                double: given.yes("double"),
            },
            "type_text" => Action::TypeText {
                text: given.text("text"),
                at: given.optional_point(),
                replace_all: given.yes("replace_all"),
            },
            "press_keys" => Action::PressKeys {
                keys: given.text("keys"),
                at: given.optional_point(),
            },
            "hold_keys" => Action::HoldKeys {
                keys: given.text("keys"),
                seconds: given.real("seconds").unwrap_or(0.0),
            },
            "scroll" => Action::Scroll {
                at,
                down: !given.is("direction", "up"),
                amount: given.number("amount").unwrap_or(3),
            },
            "move_mouse" => Action::MoveMouse { at },
            "drag" => Action::Drag {
                from: given.point("from_x", "from_y"),
                to: given.point("to_x", "to_y"),
                right,
                seconds: given.real("seconds").unwrap_or(0.5),
            },
            "move_to_agent_screen" => Action::MoveToAgentScreen,
            "move_back" => Action::MoveBack,
            _ => return None,
        })
    }

    /// Its label in the preview, and where (None: in the middle of the window).
    /// None at all if Claude only looked: that isn't shown.
    pub fn in_preview(&self) -> Option<(String, Option<Point>)> {
        Some(match self {
            Action::Look | Action::Wait(_) | Action::Record(_) => return None,
            Action::MoveToAgentScreen | Action::MoveBack => return None,
            Action::Click {
                at, right: true, ..
            } => ("right click".into(), Some(*at)),
            Action::Click { at, .. } => ("left click".into(), Some(*at)),
            Action::TypeText { at, .. } => ("type".into(), *at),
            Action::PressKeys { keys, at } => (keys.clone(), *at),
            Action::HoldKeys { keys, .. } => (format!("held {keys}"), None),
            Action::Scroll { at, .. } => ("scroll".into(), Some(*at)),
            Action::MoveMouse { at } => ("mouse here".into(), Some(*at)),
            Action::Drag { to, .. } => ("drag".into(), Some(*to)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server;
    use serde_json::json;

    fn read(tool: &str, arguments: Value) -> Request {
        Request::read(tool, arguments.as_object().unwrap()).unwrap()
    }

    #[test]
    fn every_tool_can_be_read() {
        for tool in server::tools() {
            let name = tool["name"].as_str().unwrap();
            assert!(Request::read(name, &Map::new()).is_some(), "{name}");
        }
        assert_eq!(Request::read("fly", &Map::new()), None);
    }

    /// What a tool's description says counts if an argument is left out must be true.
    #[test]
    fn the_defaults_are_the_ones_claude_is_told() {
        for tool in server::tools() {
            let name = tool["name"].as_str().unwrap();
            let properties = tool["inputSchema"]["properties"].as_object().unwrap();
            let told: Map<String, Value> = properties
                .iter()
                .filter_map(|(key, property)| Some((key.clone(), property.get("default")?.clone())))
                .collect();
            let left_out = Request::read(name, &Map::new());
            assert_eq!(Request::read(name, &told), left_out, "{name}");
        }
    }

    #[test]
    fn arguments_arrive_where_they_belong() {
        let click = json!({"window_id": 7, "x": 3, "y": 4, "button": "right", "double": true});
        let wanted = Action::Click {
            at: (3, 4),
            right: true,
            double: true,
        };
        assert_eq!(read("click", click), Request::Window(7, wanted));

        let x_alone_is_no_point = json!({"window_id": 7, "text": "hi", "x": 3, "y": null});
        let wanted = Action::TypeText {
            text: "hi".into(),
            at: None,
            replace_all: false,
        };
        let typing = read("type_text", x_alone_is_no_point);
        assert_eq!(typing, Request::Window(7, wanted));

        let start = json!({"program": "a.exe", "folder": "C:", "arguments": ["--test"]});
        let Request::StartProgram(start) = read("start_program", start) else {
            panic!("not a start");
        };
        // the user's copy gets the same, unless Claude says otherwise
        assert_eq!(start.play_arguments, ["--test"]);
    }
}
