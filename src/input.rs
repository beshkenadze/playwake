use serde_json::Value;

pub struct Controller {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    gilrs: Option<gilrs::Gilrs>,
    last: Option<Value>,
}

impl Controller {
    pub fn new() -> Self {
        Self {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            gilrs: gilrs::Gilrs::new().ok(),
            last: None,
        }
    }

    pub fn poll(&mut self) -> Option<Value> {
        let state = self.state()?;
        if self.last.as_ref() == Some(&state) { return None; }
        self.last = Some(state.clone());
        Some(state)
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    fn state(&mut self) -> Option<Value> { None }

    #[cfg(any(target_os = "windows", target_os = "macos"))]
    fn state(&mut self) -> Option<Value> {
        use gilrs::{Axis, Button};
        use serde_json::json;
        let inputs = self.gilrs.as_mut()?;
        while inputs.next_event().is_some() {}
        let Some((_, gamepad)) = inputs.gamepads().find(|(_, pad)| pad.is_connected()) else {
            return Some(json!({"action":"gamepad","axes":[0,0,0,0],"buttons":0,"lt":0,"rt":0}));
        };
        let value = |axis| (gamepad.value(axis).clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let trigger = |button| gamepad.button_data(button).map(|data|
            (data.value().clamp(0.0, 1.0) * 65535.0).round() as u16).unwrap_or(0);
        let axes = [value(Axis::LeftStickX), -value(Axis::LeftStickY),
            value(Axis::RightStickX), -value(Axis::RightStickY)];
        use playwake_core::input::Button as Pad;
        let buttons = [
            (Button::Mode, Pad::Guide), (Button::Start, Pad::Menu), (Button::Select, Pad::View), (Button::South, Pad::A),
            (Button::East, Pad::B), (Button::West, Pad::X), (Button::North, Pad::Y), (Button::DPadUp, Pad::DpadUp),
            (Button::DPadDown, Pad::DpadDown), (Button::DPadLeft, Pad::DpadLeft), (Button::DPadRight, Pad::DpadRight),
            (Button::LeftTrigger, Pad::LeftBumper), (Button::RightTrigger, Pad::RightBumper),
            (Button::LeftThumb, Pad::LeftThumb), (Button::RightThumb, Pad::RightThumb)
        ].into_iter().filter(|(button, _)| gamepad.is_pressed(*button))
            .fold(0_u16, |mask, (_, pad)| mask | pad.bit());
        Some(json!({"action":"gamepad","axes":axes,"buttons":buttons,
            "lt":trigger(Button::LeftTrigger2),"rt":trigger(Button::RightTrigger2)}))
    }
}
