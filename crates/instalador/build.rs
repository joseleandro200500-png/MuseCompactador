fn main() {
    #[cfg(windows)]
    {
        let _ = embed_resource::compile("assets/icone.rc", embed_resource::NONE);
    }
}
