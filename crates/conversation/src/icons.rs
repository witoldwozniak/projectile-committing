//! Icons that the shared set doesn't have, drawn for this app in the same strokes.

use rune::Icon;

macro_rules! strokes {
    ($name:literal, $path:literal) => {
        Icon {
            name: $name,
            view: 16.0,
            body: concat!(
                "<path d=\"",
                $path,
                "\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>"
            ),
        }
    };
}

pub static SMILE: Icon = strokes!(
    "smile",
    "M8 1.8A6.2 6.2 0 1 1 8 14.2A6.2 6.2 0 1 1 8 1.8M5.4 9.6C6.1 10.7 7 11.2 8 11.2C9 11.2 9.9 10.7 10.6 9.6M6 6V6.6M10 6V6.6"
);
pub static REPLY: Icon = strokes!("reply", "M6.5 3.5L2.5 7.5L6.5 11.5M2.5 7.5H9.5C12 7.5 13.5 9 13.5 11.5V12.5");
pub static FORWARD: Icon = strokes!("forward", "M9.5 3.5L13.5 7.5L9.5 11.5M13.5 7.5H6.5C4 7.5 2.5 9 2.5 11.5V12.5");
pub static BOOKMARK: Icon = strokes!("bookmark", "M4 2.5H12V13.5L8 10.5L4 13.5V2.5Z");
pub static CLOCK: Icon = strokes!("clock", "M8 1.8A6.2 6.2 0 1 1 8 14.2A6.2 6.2 0 1 1 8 1.8M8 4.5V8L10.5 9.5");
pub static MORE: Icon = Icon {
    name: "more",
    view: 16.0,
    body: "<path d=\"M2.4 8A1.1 1.1 0 1 1 4.6 8A1.1 1.1 0 1 1 2.4 8M6.9 8A1.1 1.1 0 1 1 9.1 8A1.1 1.1 0 1 1 6.9 8M11.4 8A1.1 1.1 0 1 1 13.6 8A1.1 1.1 0 1 1 11.4 8\" fill=\"currentColor\"/>",
};
