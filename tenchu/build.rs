fn main() {
    // Does nothing unless the target is Windows.
    embed_resource::compile("res/tenchu.rc", embed_resource::NONE)
        .manifest_optional()
        .unwrap();
}
