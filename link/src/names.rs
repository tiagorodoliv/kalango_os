//! Nomes que vêm de outro aparelho: o que pode ir para a tela e para o disco.

/// Maior nome de aparelho, em caracteres.
const MAX_DEVICE_NAME: usize = 64;
/// Maior nome de arquivo, em bytes. O limite do Linux é 255; a folga é para o
/// " (n)" dos repetidos.
const MAX_FILE_NAME: usize = 200;

/// Caracteres que não aparecem ou que invertem a ordem do texto: com eles,
/// `foto<U+202E>gpj.desktop` é mostrado como se terminasse em `.jpg`.
fn deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}'
            // Letras e símbolos que são desenhados em branco.
            | '\u{115f}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{ffa0}')
}

/// Texto de uma linha sem caracteres que enganam quem lê.
///
/// Espaços seguidos viram um: quarenta deles empurrariam a extensão de
/// `foto.jpg      .desktop` para fora da tela.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().filter(|c| !deceptive(*c)) {
        if !c.is_whitespace() {
            out.push(c);
        } else if !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out
}

/// Nome de um aparelho pronto para a tela.
pub fn device(name: &str) -> String {
    let clean: String = visible(name).trim().chars().take(MAX_DEVICE_NAME).collect();
    if clean.is_empty() { "?".into() } else { clean }
}

/// Nome seguro para gravar um arquivo recebido: nunca um caminho, nem oculto.
pub fn file(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    // Os símbolos são proibidos no Windows e em pendrives FAT32/exFAT.
    let clean: String = visible(last).chars().filter(|c| !r#"<>:"|?*"#.contains(*c)).collect();
    let clean = clean.trim_start_matches([' ', '.']).trim_end_matches([' ', '.']);
    if clean.is_empty() {
        return "arquivo".into();
    }
    let (stem, ext) = split_extension(clean);
    // Encurta só o começo: a extensão diz com que programa o arquivo abre.
    let stem = cut(stem, MAX_FILE_NAME - ext.len());
    let first = stem.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    // Nomes de dispositivos do Windows (CON, COM1...), em qualquer extensão.
    let device = matches!(first.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (first.len() == 4
            && (first.starts_with("COM") || first.starts_with("LPT"))
            && first.ends_with(|c: char| c.is_ascii_digit()));
    format!("{}{stem}{ext}", if device { "_" } else { "" })
}

/// Separa `foto.jpg` em `foto` e `.jpg`; extensão longa demais não conta.
pub(crate) fn split_extension(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i <= 20 => name.split_at(i),
        _ => (name, ""),
    }
}

fn cut(text: &str, max: usize) -> &str {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// Arquivo que executa algo ao ser aberto: a interface deve avisar.
pub fn runs_code(name: &str) -> bool {
    const RISKY: &[&str] = &[
        ".desktop", ".sh", ".bash", ".zsh", ".run", ".appimage", ".deb", ".rpm", ".flatpakref", ".py", ".pl", ".jar",
        ".fish", ".rb", ".bin", ".flatpak", ".exe", ".msi", ".msix", ".bat", ".cmd", ".com", ".scr", ".pif", ".cpl",
        ".ps1", ".vbs", ".js", ".jse", ".wsf", ".reg", ".lnk", ".url", ".hta", ".html", ".htm", ".docm", ".xlsm", ".apk",
    ];
    RISKY.contains(&split_extension(name).1.to_ascii_lowercase().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nome_recebido_nunca_vira_caminho() {
        assert_eq!(file("../../.bashrc"), "bashrc");
        assert_eq!(file("/etc/passwd"), "passwd");
        assert_eq!(file("C:\\Users\\ana\\foto.jpg"), "foto.jpg");
        assert_eq!(file("a\nb\0.txt"), "ab.txt");
        assert_eq!(file(".."), "arquivo");
        assert_eq!(file(""), "arquivo");
        assert_eq!(file("ação.pdf"), "ação.pdf");
    }

    #[test]
    fn nome_enganoso_mostra_a_extensao_de_verdade() {
        let name = file("foto\u{202e}gpj.desktop");
        assert_eq!(name, "fotogpj.desktop");
        assert!(runs_code(&name) && runs_code("a.EXE") && !runs_code("foto.jpg"));
        assert_eq!(file(&format!("foto.jpg{}\u{3164}.desktop", " \u{a0}".repeat(40))), "foto.jpg .desktop");
        assert_eq!(device("Ana\u{200b}\n"), "Ana");
        assert_eq!(device("\u{202e}"), "?");
    }

    #[test]
    fn corta_sem_perder_a_extensao_e_evita_nomes_do_windows() {
        let long = file(&format!("{}.pdf", "é".repeat(300)));
        assert!(long.len() <= MAX_FILE_NAME && long.ends_with("é.pdf"));
        assert_eq!(file("con.txt"), "_con.txt");
        assert_eq!(file("LPT1"), "_LPT1");
        assert_eq!(file("conta.txt"), "conta.txt");
    }
}
