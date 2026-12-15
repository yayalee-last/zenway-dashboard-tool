use std::{fs, path::Path};

fn main() {
    // Stage only the renderer and the public icon. Never embed the repository root.
    let root = Path::new("web");
    if root.exists() {
        fs::remove_dir_all(root).unwrap();
    }
    fs::create_dir_all(root.join("renderer")).unwrap();
    fs::create_dir_all(root.join("assets")).unwrap();
    for file in [
        "index.html",
        "style.css",
        "app.js",
        "item-order.js",
        "floating-ball.html",
        "floating-preview.html",
        "floating-preview.js",
        "image-preview.html",
        "image-preview.js",
        "image-preview.css",
    ] {
        let input = format!("../../renderer/{file}");
        println!("cargo:rerun-if-changed={input}");
        let output = root.join("renderer").join(file);
        if file.ends_with(".html") {
            let html = fs::read_to_string(input).unwrap();
            let html = html
                .replace(
                    "default-src ",
                    "connect-src ipc: http://ipc.localhost; default-src ",
                )
                .replace("data: http: https:", "data:")
                .replace("</head>", "<script src=\"bridge.js\"></script></head>");
            fs::write(output, html).unwrap();
        } else {
            fs::copy(input, output).unwrap();
        }
    }
    println!("cargo:rerun-if-changed=bridge.js");
    println!("cargo:rerun-if-changed=../../assets/icon.png");
    fs::copy("bridge.js", root.join("renderer/bridge.js")).unwrap();
    fs::copy("../../assets/icon.png", root.join("assets/icon.png")).unwrap();
    tauri_build::build()
}
