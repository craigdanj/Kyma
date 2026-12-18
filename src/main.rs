fn main() {
    if let Err(e) = ichos::standalone::run::<klavion::Klavion>() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
