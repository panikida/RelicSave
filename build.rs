use std::env;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=assets/logo.png");

    if cfg!(target_os = "windows") {
        let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
        let ico_path = out_dir.join("logo.ico");

        // Читаем картинку с автоопределением реального формата (JPEG/PNG/WebP), не глядя на расширение
        let img = image::ImageReader::open("assets/logo.png")
            .expect("Не найден файл assets/logo.png")
            .with_guessed_format()
            .expect("Не удалось определить формат assets/logo.png")
            .decode()
            .expect("Ошибка декодирования картинки assets/logo.png")
            .resize_exact(256, 256, image::imageops::FilterType::Lanczos3);

        img.save_with_format(&ico_path, image::ImageFormat::Ico)
            .expect("Не удалось создать .ico из assets/logo.png");

        let mut res = winres::WindowsResource::new();
        res.set_icon(ico_path.to_str().unwrap());
        res.compile().expect("Ошибка вшивания иконки в .exe");
    }
}