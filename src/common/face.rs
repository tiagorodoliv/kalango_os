//! Foto da conta (Configurações → Usuários), como no Ubuntu.
//!
//! A foto fica no AccountsService (`/var/lib/AccountsService/icons/<conta>`),
//! que a tela de login (rodando como `_greetd`) e a tela de bloqueio (módulo
//! userinfo do gtklock) já sabem ler. A própria pessoa troca a foto pelo D-Bus
//! (`org.freedesktop.Accounts.User.SetIconFile`), sem senha: o polkit libera
//! `change-own-user-data` para a sessão ativa. Uma cópia fica em `~/.face`,
//! que outros programas usam.
//!
//! Para a tela, a foto é recortada em círculo aqui no Rust (com alfa), porque
//! o renderer de software não recorta imagem com `border-radius`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use image::{DynamicImage, RgbaImage, imageops::FilterType};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

/// Pasta das fotos do AccountsService.
const ICONS_DIR: &str = "/var/lib/AccountsService/icons";
/// Lado da foto gravada (`~/.face`, AccountsService).
const SAVED_SIZE: u32 = 256;
/// Lado da foto na tela (o maior avatar tem 92 px lógicos; com escala 2).
const SHOWN_SIZE: u32 = 192;
/// Imagens maiores que isso não são abertas (a gravada tem ~100 KB).
const MAX_BYTES: u64 = 40 * 1024 * 1024;

thread_local! {
    /// Fotos já recortadas, por arquivo (refeitas se o arquivo mudar): a tela
    /// de login relê as contas a cada 2 s.
    static CACHE: RefCell<HashMap<PathBuf, (SystemTime, Image)>> = RefCell::new(HashMap::new());
}

/// `~/.face` de quem está usando.
fn own_face() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".face"))
}

/// Arquivo da foto da conta `login`: a do AccountsService ou, para quem está
/// usando, o `~/.face`.
pub fn path_for(login: &str) -> Option<PathBuf> {
    if login.is_empty() || login.contains('/') {
        return None;
    }
    let system = Path::new(ICONS_DIR).join(login);
    if system.is_file() {
        return Some(system);
    }
    let mine = std::env::var("USER").is_ok_and(|u| u == login);
    own_face().filter(|f| mine && f.is_file())
}

/// Recorta o centro da imagem num quadrado de `side` pixels.
pub fn square(img: &DynamicImage, side: u32) -> RgbaImage {
    img.resize_to_fill(side, side, FilterType::Lanczos3).to_rgba8()
}

/// Deixa transparente o que fica fora do círculo inscrito (borda suave de 1 px).
pub fn round(img: &mut RgbaImage) {
    let side = img.width().min(img.height()) as f32;
    let r = side / 2.0;
    for (x, y, px) in img.enumerate_pixels_mut() {
        let dx = x as f32 + 0.5 - r;
        let dy = y as f32 + 0.5 - r;
        let cover = (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
        px.0[3] = (px.0[3] as f32 * cover).round() as u8;
    }
}

/// Abre uma imagem pelo conteúdo (o nome pode não dizer o formato).
fn open(path: &Path) -> Option<DynamicImage> {
    if std::fs::metadata(path).ok()?.len() > MAX_BYTES {
        return None;
    }
    image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()
}

/// Pasta dos avatares padrão (pacote kalango-shell; fotos de `assets/avatares/fotos.py`
/// e o da marca de `assets/avatares/gerar.py`).
pub const AVATARS_DIR: &str = "/usr/share/kalango/avatares";

/// Avatares padrão, o do Kalango primeiro e os outros por nome.
pub fn avatars() -> Vec<PathBuf> {
    avatars_in(Path::new(AVATARS_DIR))
}

/// Avatares (PNG ou JPEG; as fotos são JPEG) da pasta `dir`, o do Kalango
/// primeiro e os outros por nome.
pub fn avatars_in(dir: &Path) -> Vec<PathBuf> {
    let image = |p: &Path| p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e, "png" | "jpg" | "jpeg"));
    let mut list: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).filter(|p| image(p)).collect())
        .unwrap_or_default();
    list.sort_by_key(|p| (p.file_stem().is_none_or(|s| s != "kalango"), p.clone()));
    list
}

/// Imagem redonda de um arquivo, para a tela (sem cache: a galeria lê uma vez).
pub fn round_image(path: &Path) -> Option<Image> {
    let mut rgba = square(&open(path)?, SHOWN_SIZE);
    round(&mut rgba);
    let buffer = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height());
    Some(Image::from_rgba8(buffer))
}

/// Foto redonda da conta `login` para a tela (`None` = sem foto: a tela
/// mostra a inicial).
pub fn photo(login: &str) -> Option<Image> {
    let path = path_for(login)?;
    let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok()?;
    if let Some(img) = CACHE.with(|c| c.borrow().get(&path).filter(|(t, _)| *t == modified).map(|(_, i)| i.clone())) {
        return Some(img);
    }
    let img = round_image(&path)?;
    CACHE.with(|c| c.borrow_mut().insert(path, (modified, img.clone())));
    Some(img)
}

/// Foto da conta para a tela, ou a imagem vazia (a tela mostra a inicial).
pub fn photo_or_empty(login: &str) -> Image {
    photo(login).unwrap_or_default()
}

/// Objeto D-Bus da conta no AccountsService.
fn accounts_object(login: &str) -> Result<String, String> {
    let out = Command::new("gdbus")
        .args([
            "call",
            "--system",
            "--dest",
            "org.freedesktop.Accounts",
            "--object-path",
            "/org/freedesktop/Accounts",
            "--method",
            "org.freedesktop.Accounts.FindUserByName",
            login,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("gdbus: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    // Saída: (objectpath '/org/freedesktop/Accounts/User1000',)
    let text = String::from_utf8_lossy(&out.stdout);
    text.split('\'').nth(1).filter(|p| p.starts_with('/')).map(String::from).ok_or_else(|| text.trim().to_string())
}

/// Passa a foto para o AccountsService ("" tira a foto).
fn set_icon_file(file: &str) -> Result<(), String> {
    let login = std::env::var("USER").map_err(|_| "sem $USER".to_string())?;
    let object = accounts_object(&login)?;
    let out = Command::new("gdbus")
        .args([
            "call",
            "--system",
            "--dest",
            "org.freedesktop.Accounts",
            "--object-path",
            &object,
            "--method",
            "org.freedesktop.Accounts.User.SetIconFile",
            file,
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("gdbus: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_string()) }
}

/// Usa a imagem `source` como foto de quem está usando: recorta o centro num
/// quadrado, grava em `~/.face` (PNG) e passa ao AccountsService.
pub fn set_own(source: &Path) -> Result<(), String> {
    let img = open(source).ok_or_else(|| {
        crate::common::i18n::tr("This file is not an image.", "Esse arquivo não é uma imagem.").to_string()
    })?;
    let face = own_face().ok_or("sem pasta pessoal")?;
    square(&img, SAVED_SIZE).save_with_format(&face, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    set_icon_file(&face.to_string_lossy())
}

/// Tira a foto de quem está usando (volta a inicial).
pub fn remove_own() -> Result<(), String> {
    if let Some(face) = own_face() {
        let _ = std::fs::remove_file(face);
    }
    set_icon_file("")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorte_quadrado_e_redondo() {
        let img = DynamicImage::ImageRgba8(RgbaImage::from_pixel(300, 120, image::Rgba([10, 200, 30, 255])));
        let mut sq = square(&img, 64);
        assert_eq!((sq.width(), sq.height()), (64, 64));
        round(&mut sq);
        // Cantos transparentes, centro opaco, cor mantida.
        assert_eq!(sq.get_pixel(0, 0).0[3], 0);
        assert_eq!(sq.get_pixel(63, 63).0[3], 0);
        assert_eq!(sq.get_pixel(32, 32).0, [10, 200, 30, 255]);
        // Meio da borda de cima: dentro do círculo.
        assert!(sq.get_pixel(32, 1).0[3] > 200);
    }

    #[test]
    fn conta_invalida_sem_foto() {
        assert!(path_for("").is_none());
        assert!(path_for("../etc").is_none());
    }
}
