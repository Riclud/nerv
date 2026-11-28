//! Points stack frames at the original source when a module was compiled first.

use nerv_engine::Modules;

/// Rewrites every `(name:line:column)` frame the runtime can map; other lines stay as they are.
pub fn remap(stack: &str, modules: &dyn Modules) -> String {
    let lines: Vec<String> = stack
        .lines()
        .map(|line| remap_frame(line, modules))
        .collect();

    lines.join("\n")
}

fn remap_frame(line: &str, modules: &dyn Modules) -> String {
    let Some((head, place)) = frame_place(line) else {
        return line.to_string();
    };

    let Some((name, frame_line, column)) = split_place(place) else {
        return line.to_string();
    };

    let Some((line, column)) = modules.original_position(name, frame_line, column) else {
        return format!("{head}({place})");
    };

    format!("{head}({name}:{line}:{column})")
}

// QuickJS writes a frame as `    at fn (place)` with the place in the last parentheses.
fn frame_place(line: &str) -> Option<(&str, &str)> {
    let inner = line.strip_suffix(')')?;
    let open = inner.rfind('(')?;

    Some((&inner[..open], &inner[open + 1..]))
}

fn split_place(place: &str) -> Option<(&str, u32, u32)> {
    let (rest, column) = place.rsplit_once(':')?;
    let (name, line) = rest.rsplit_once(':')?;

    Some((name, line.parse().ok()?, column.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ShiftByOne;

    impl Modules for ShiftByOne {
        fn resolve(&self, _base: &str, _specifier: &str) -> Result<String, String> {
            Err("unused".to_string())
        }

        fn load(&self, _name: &str) -> Result<String, String> {
            Err("unused".to_string())
        }

        fn original_position(&self, name: &str, line: u32, column: u32) -> Option<(u32, u32)> {
            name.ends_with(".ts").then_some((line + 1, column + 1))
        }
    }

    #[test]
    fn maps_frames_of_compiled_modules_only() {
        let stack = "    at f (/a/x.ts:2:5)\n    at <anonymous> (/a/y.js:7:1)\n    at native";

        assert_eq!(
            remap(stack, &ShiftByOne),
            "    at f (/a/x.ts:3:6)\n    at <anonymous> (/a/y.js:7:1)\n    at native"
        );
    }
}
