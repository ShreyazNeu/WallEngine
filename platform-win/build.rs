fn main() {
    println!("cargo:rerun-if-changed=assets/logo.png");
    let icon = image::open("assets/logo.png")
        .expect("robot logo")
        .into_rgba8();
    assert_eq!(icon.dimensions(), (128, 128));
    let out = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    std::fs::write(out.join("logo.rgba"), icon.as_raw()).unwrap();
    // CreateIcon takes a bottom-up, premultiplied BGRA bitmap.
    let mut tray = image::imageops::thumbnail(&icon, 32, 32);
    image::imageops::flip_vertical_in_place(&mut tray);
    for pixel in tray.pixels_mut() {
        let [r, g, b, a] = pixel.0;
        let premul = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
        pixel.0 = [premul(b), premul(g), premul(r), a];
    }
    std::fs::write(out.join("tray.bgra"), tray.as_raw()).unwrap();
}
