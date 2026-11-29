//! Which video decoder a client uses. The rule is the same on every device;
//! a frontend only reports what its hardware decoder does and names its own
//! elements for the kinds below.

/// A kind of video decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decoder {
    Hardware,
    Software,
}

/// What a frontend found out about its hardware decoder for a codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hardware {
    /// There is none, or it does not decode.
    Missing,
    /// It hands a frame on only when the next one arrives: a frame of delay.
    HoldsFrame,
    /// It hands each frame on as soon as it is decoded.
    Immediate,
}

/// The decoders to try, best first: the hardware one when it is there and
/// adds no delay, the software one otherwise.
pub fn order(hardware: Hardware) -> [Decoder; 2] {
    match hardware {
        Hardware::Immediate => [Decoder::Hardware, Decoder::Software],
        Hardware::Missing | Hardware::HoldsFrame => [Decoder::Software, Decoder::Hardware],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_goes_first_only_when_it_adds_no_delay() {
        assert_eq!(order(Hardware::Immediate), [Decoder::Hardware, Decoder::Software]);
        assert_eq!(order(Hardware::HoldsFrame), [Decoder::Software, Decoder::Hardware]);
        assert_eq!(order(Hardware::Missing), [Decoder::Software, Decoder::Hardware]);
    }
}
