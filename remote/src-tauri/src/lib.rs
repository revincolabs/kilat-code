// Kilat Remote: the phone app. All of it is the web app in remote/src; the
// Rust side only provides the WebSocket client (LAN addresses, no browser
// restrictions) and, on phones, the QR code scanner.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().plugin(tauri_plugin_websocket::init());
    #[cfg(mobile)]
    let builder = builder.plugin(tauri_plugin_barcode_scanner::init());
    builder
        .run(tauri::generate_context!())
        .expect("error while running Kilat Remote");
}
