use font_loader::system_fonts;

/// Bytes of the system monospace font. Looking fonts up queries fontconfig and reads the font
/// file, which is too slow to do every frame, so renderers call this once and keep the bytes.
pub(crate) fn monospace_font_bytes() -> Vec<u8> {
    let mut property = system_fonts::FontPropertyBuilder::new().monospace().build();
    let sysfonts = system_fonts::query_specific(&mut property);
    system_fonts::get(
        &system_fonts::FontPropertyBuilder::new()
            .family(sysfonts.first().unwrap())
            .build(),
    )
    .unwrap()
    .0
}
