fn main() {
    if let Err(e) = ichos::standalone::run::<kyma::Kyma>() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
