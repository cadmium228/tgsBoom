#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    if let Err(err) = tgsboom_desktop::run_gui() {
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("tgsBoom")
            .set_description(format!("Не удалось открыть tgsBoom: {err}\nЕсли WebView2 отсутствует, запустите установщик tgsBoom."))
            .show();
        std::process::exit(2);
    }
}
