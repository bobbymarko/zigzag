// The hoops, read by the rules the app reads them by.
#[allow(dead_code)]
#[path = "../../src/hoop.rs"]
mod hoop;

use hoop::Hoop;
use serde_json::Value;
use std::fmt::Write as _;

fn main() {
    println!("cargo:rerun-if-changed=../../src/machine/profiles.json");
    println!("cargo:rerun-if-changed=../../src/machine/accessory_hoops.json");
    println!("cargo:rerun-if-changed=../../src/hoop.rs");
    println!("cargo:rerun-if-changed=build.rs");
    builtin_hoops();
    accessory_hoops();
}

fn read(name: &str) -> Value {
    let path = format!("../../src/machine/{name}");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {path}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{path} isn't JSON: {e}"))
}

fn write(name: &str, text: String) {
    let dest = std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join(name);
    std::fs::write(&dest, text).unwrap_or_else(|e| panic!("writing {name}: {e}"));
}

fn hoop(v: &Value) -> Option<Hoop> {
    Hoop::parse(v.as_str()?)
}

/// A hoop as Rust: in scope there, `Hoop` and `HoopShape`.
fn code(h: Hoop) -> String {
    format!("Hoop::new({:?}, {:?}, HoopShape::{:?})", h.w, h.h, h.shape)
}

/// The built-in machines' ids, names and hoops (mm), out of
/// `src/machine/profiles.json`, as a table compiled in
/// (`machine::profile::builtin_hoops`): what the file checker needs of
/// them, without the whole file and a JSON reader in the WebAssembly
/// engine. By `Profile::from_json`'s rules; a test there holds the two
/// together.
fn builtin_hoops() {
    let v = read("profiles.json");
    let mut ids: Vec<&str> = Vec::new();
    let mut out = String::from("pub const BUILTIN_HOOPS: &[MachineHoops] = &[\n");
    for m in v["machines"].as_array().expect("profiles.json has no \"machines\" list") {
        let (Some(id), Some(name)) = (m["id"].as_str(), m["name"].as_str().map(str::trim)) else {
            continue;
        };
        let list = |key: &str| m[key].as_array().into_iter().flatten().filter_map(hoop);
        let mut hoops: Vec<Hoop> = Vec::new();
        for h in list("hoops").filter(|h| h.shape == hoop::HoopShape::Rect).chain(list("shaped_hoops")) {
            if !hoops.contains(&h) {
                hoops.push(h);
            }
        }
        if name.is_empty() || hoops.is_empty() || ids.contains(&id) {
            continue;
        }
        ids.push(id);
        let hoops: Vec<String> = hoops.into_iter().map(code).collect();
        writeln!(out, "    MachineHoops {{ id: {id:?}, name: {name:?}, hoops: &[{}] }},", hoops.join(", ")).unwrap();
    }
    out.push_str("];\n");
    write("builtin_hoops.rs", out);
}

/// `src/machine/accessory_hoops.json` as a table (`machine::accessory`).
/// One entry that can't be read stops the build.
fn accessory_hoops() {
    let v = read("accessory_hoops.json");
    let mut out = String::from("pub const BRANDS: &[Brand] = &[\n");
    for b in v["brands"].as_array().expect("accessory_hoops.json has no \"brands\" list") {
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_else(|| panic!("no {key:?} in {v}")).to_string();
        writeln!(out, "    Brand {{ name: {:?}, source: {:?}, hoops: &[", text(b, "brand"), text(b, "source")).unwrap();
        for h in b["hoops"].as_array().expect("a brand with no hoops") {
            let field = hoop(&h["hoop"]).unwrap_or_else(|| panic!("no hoop in {h}"));
            let melco = match h.get("melco") {
                Some(m) => format!("Some({})", code(hoop(m).unwrap_or_else(|| panic!("no hoop in {h}")))),
                None => "None".into(),
            };
            writeln!(out, "        Accessory {{ id: {:?}, name: {:?}, field: {}, melco: {melco} }},", text(h, "id"), text(h, "name"), code(field)).unwrap();
        }
        out.push_str("    ] },\n");
    }
    out.push_str("];\n");
    write("accessory_hoops.rs", out);
}
