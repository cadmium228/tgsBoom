fn main() {
    match tgsboom_desktop::run_cli() {
        Ok(code) => std::process::exit(code),
        Err(err) => {
            eprintln!("Ошибка: {err}");
            std::process::exit(2);
        }
    }
}
