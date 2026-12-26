//! Lógica do Muse Compactador, separada da janela para poder ser testada.
//!
//! Programa 100% original em Rust, inspirado nas funções do WinRAR —
//! nenhum código da RARLAB e não é fork do WinRAR. Abre/extrai ZIP,
//! 7Z, RAR (1.3 ao 7, com senha), ISO, TAR, TAR.GZ, TAR.XZ, GZ e XZ;
//! cria ZIP, 7Z, RAR e TAR.GZ, com senha no ZIP, 7Z e RAR. A página
//! dentro da janela só desenha; quem compacta
//! e extrai é este código.

pub mod arquivo;
pub mod atualizacao;
pub mod criar;
pub mod registro;

use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

/// Pausa da operação atual (botão Pausa do diálogo de progresso,
/// igual ao WinRAR). Uma operação por vez, então um flag global
/// basta; os laços de cópia esperam aqui enquanto estiver pausado.
static PAUSADO: AtomicBool = AtomicBool::new(false);

pub fn definir_pausa(pausado: bool) {
    PAUSADO.store(pausado, Ordering::Relaxed);
}

pub fn pausado() -> bool {
    PAUSADO.load(Ordering::Relaxed)
}

/// Espera enquanto pausado; acorda na hora se cancelar.
pub fn aguardar_se_pausado(cancelar: &AtomicBool) {
    while PAUSADO.load(Ordering::Relaxed) && !cancelar.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(80));
    }
}
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Pasta de dados: %LOCALAPPDATA%\MuseCompactador no Windows.
pub fn pasta_dados() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        if !local.is_empty() {
            return PathBuf::from(local).join("MuseCompactador");
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        if !appdata.is_empty() {
            return PathBuf::from(appdata).join("MuseCompactador");
        }
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("MuseCompactador-dados")))
        .unwrap_or_else(|| PathBuf::from("MuseCompactador-dados"))
}

pub fn caminho_log() -> PathBuf {
    pasta_dados().join("log.txt")
}

pub fn caminho_dados() -> PathBuf {
    pasta_dados().join("dados.json")
}

/// Acrescenta uma linha ao log (melhor esforço, nunca quebra o
/// programa). Flush a cada linha: se o processo morrer no estágio
/// seguinte, a última linha diz exatamente onde ele estava.
/// Nunca registra senhas.
pub fn log(mensagem: &str) {
    let dir = pasta_dados();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut arquivo) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(caminho_log())
    {
        let _ = writeln!(arquivo, "{mensagem}");
        let _ = arquivo.flush();
    }
}

thread_local! {
    static PANIC_TRATADO: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn panic_sendo_tratado() -> bool {
    PANIC_TRATADO.with(|f| f.get())
}

pub fn texto_do_panic(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(texto) = payload.downcast_ref::<&str>() {
        texto.to_string()
    } else if let Some(texto) = payload.downcast_ref::<String>() {
        texto.clone()
    } else {
        "erro interno sem mensagem".to_string()
    }
}

/// Executa `f` convertendo um eventual panic em `Err` visível, em
/// vez de fechar em silêncio.
pub fn executar_protegido<T>(contexto: &str, f: impl FnOnce() -> T) -> Result<T, String> {
    PANIC_TRATADO.with(|flag| flag.set(true));
    let resultado = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    PANIC_TRATADO.with(|flag| flag.set(false));
    resultado.map_err(|payload| {
        let texto = texto_do_panic(&*payload);
        log(&format!("panic convertido em erro em {contexto}: {texto}"));
        format!(
            "erro interno inesperado em {contexto}: {texto}. O programa \
             continua aberto; o registro está em {}",
            caminho_log().display()
        )
    })
}

/// Preferências que sobrevivem ao fechar e reabrir. Salvas a cada
/// mudança, não só ao fechar. Senhas nunca são salvas.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Dados {
    /// Arquivos compactados abertos recentemente (mais novo primeiro).
    #[serde(default)]
    pub recentes: Vec<String>,
    #[serde(default)]
    pub ultima_pasta_extracao: String,
    /// "zip" | "7z" | "tar.gz"
    #[serde(default = "formato_padrao")]
    pub formato_criacao: String,
    /// 0 = armazenar, 1 = rápido, 6 = normal, 9 = máximo
    #[serde(default = "nivel_padrao")]
    pub nivel: u32,
    /// "substituir" | "pular" | "renomear"
    #[serde(default = "politica_padrao")]
    pub politica: String,
    #[serde(default)]
    pub associacao_ativada: bool,
}

fn formato_padrao() -> String {
    "zip".to_string()
}
fn nivel_padrao() -> u32 {
    6
}
fn politica_padrao() -> String {
    "renomear".to_string()
}

impl Default for Dados {
    fn default() -> Self {
        Dados {
            recentes: Vec::new(),
            ultima_pasta_extracao: String::new(),
            formato_criacao: formato_padrao(),
            nivel: nivel_padrao(),
            politica: politica_padrao(),
            associacao_ativada: false,
        }
    }
}

impl Dados {
    pub fn carregar_de(caminho: &std::path::Path) -> Dados {
        std::fs::read_to_string(caminho)
            .ok()
            .and_then(|texto| serde_json::from_str(&texto).ok())
            .unwrap_or_default()
    }

    pub fn salvar_em(&self, caminho: &std::path::Path) -> Result<(), String> {
        if let Some(pasta) = caminho.parent() {
            std::fs::create_dir_all(pasta).map_err(|e| e.to_string())?;
        }
        let texto = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(caminho, texto).map_err(|e| e.to_string())
    }

    pub fn registrar_recente(&mut self, caminho: &str) {
        self.recentes.retain(|c| c != caminho);
        self.recentes.insert(0, caminho.to_string());
        self.recentes.truncate(12);
    }
}

/// "1,5 MB", "512 B" — vírgula decimal, como no Brasil.
pub fn formatar_tamanho(bytes: u64) -> String {
    const UNIDADES: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut valor = bytes as f64;
    let mut unidade = 0;
    while valor >= 1024.0 && unidade < UNIDADES.len() - 1 {
        valor /= 1024.0;
        unidade += 1;
    }
    let texto = if valor >= 100.0 {
        format!("{valor:.0}")
    } else {
        format!("{valor:.1}")
    };
    format!("{} {}", texto.replace('.', ","), UNIDADES[unidade])
}

/// Deslocamento do fuso local em segundos (Windows lê do sistema).
pub fn fuso_local_segundos() -> i64 {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
        unsafe {
            let mut info: TIME_ZONE_INFORMATION = std::mem::zeroed();
            let resultado = GetTimeZoneInformation(&mut info);
            // UTC = local + Bias (+ Standard/Daylight conforme a época)
            let mut bias = info.Bias;
            if resultado == 2 {
                bias += info.DaylightBias;
            } else if resultado == 1 {
                bias += info.StandardBias;
            }
            return -(bias as i64) * 60;
        }
    }
    #[cfg(not(windows))]
    {
        -3 * 3600
    }
}

/// Data/hora Unix (UTC) -> "23/12/2026 21:51" no fuso dado.
pub fn formatar_data(unix: i64, fuso_segundos: i64) -> String {
    let local = unix + fuso_segundos;
    let dias = local.div_euclid(86_400);
    let segundos = local.rem_euclid(86_400);
    let (ano, mes, dia) = civil_de_dias(dias);
    let hora = segundos / 3600;
    let minuto = (segundos % 3600) / 60;
    format!("{dia:02}/{mes:02}/{ano} {hora:02}:{minuto:02}")
}

/// Algoritmo civil-from-days (Howard Hinnant), sem dependência.
pub fn civil_de_dias(dias_desde_epoch: i64) -> (i64, u32, u32) {
    let z = dias_desde_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let ano = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dia = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if mes <= 2 { ano + 1 } else { ano }, mes, dia)
}

/// Dias desde 1970-01-01 para uma data civil (inverso do acima).
pub fn dias_de_civil(ano: i64, mes: u32, dia: u32) -> i64 {
    let ano = if mes <= 2 { ano - 1 } else { ano };
    let era = if ano >= 0 { ano } else { ano - 399 } / 400;
    let yoe = ano - era * 400;
    let mp = if mes > 2 { mes - 3 } else { mes + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + dia as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Unix (UTC) a partir de data/hora civil tratada como UTC.
pub fn unix_de_civil(ano: i64, mes: u32, dia: u32, hora: u32, minuto: u32, segundo: u32) -> i64 {
    dias_de_civil(ano, mes, dia) * 86_400
        + hora as i64 * 3600
        + minuto as i64 * 60
        + segundo as i64
}

/// Rótulo de tipo pelo nome, para a coluna "Tipo".
pub fn rotulo_tipo(nome: &str, pasta: bool) -> String {
    if pasta {
        return "Pasta".to_string();
    }
    let extensao = nome
        .rsplit('.')
        .next()
        .filter(|e| *e != nome)
        .unwrap_or("")
        .to_ascii_lowercase();
    match extensao.as_str() {
        "" => "Arquivo".to_string(),
        "exe" | "msi" | "bat" | "cmd" | "ps1" => "Aplicativo".to_string(),
        "dll" | "sys" => "Biblioteca".to_string(),
        "txt" | "md" | "log" => "Texto".to_string(),
        "pdf" => "PDF".to_string(),
        "doc" | "docx" | "odt" | "rtf" => "Documento".to_string(),
        "xls" | "xlsx" | "ods" | "csv" => "Planilha".to_string(),
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "svg" | "ico" => "Imagem".to_string(),
        "mp3" | "wav" | "ogg" | "flac" | "m4a" => "Áudio".to_string(),
        "mp4" | "mkv" | "avi" | "mov" | "webm" => "Vídeo".to_string(),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "bz2" | "zst" => "Compactado".to_string(),
        "xml" | "json" | "ini" | "cfg" | "toml" | "yaml" | "yml" => "Dados".to_string(),
        "html" | "htm" | "css" | "js" | "ts" | "rs" | "py" | "c" | "cpp" | "java" => {
            "Código".to_string()
        }
        outra => format!("Arquivo {}", outra.to_uppercase()),
    }
}

#[cfg(test)]
mod testes {
    use super::*;

    #[test]
    fn tamanhos_e_datas() {
        assert_eq!(formatar_tamanho(0), "0 B");
        assert_eq!(formatar_tamanho(512), "512 B");
        assert_eq!(formatar_tamanho(1536), "1,5 KB");
        assert_eq!(formatar_tamanho(5 * 1024 * 1024), "5,0 MB");
        // 23/12/2026 21:51 em Recife (UTC-3) = 24/12/2026 00:51 UTC
        let unix = unix_de_civil(2026, 12, 24, 0, 51, 0);
        assert_eq!(formatar_data(unix, -3 * 3600), "23/12/2026 21:51");
        assert_eq!(formatar_data(0, 0), "01/01/1970 00:00");
        // ida e volta civil
        for (a, m, d) in [(1970, 1, 1), (2000, 2, 29), (2026, 12, 23), (2107, 12, 31)] {
            assert_eq!(civil_de_dias(dias_de_civil(a, m, d)), (a, m, d));
        }
    }

    #[test]
    fn dados_e_recentes() {
        let pasta = std::env::temp_dir().join("muse-compactador-teste-dados");
        let caminho = pasta.join("dados.json");
        let mut dados = Dados::default();
        dados.registrar_recente(r"C:\a.zip");
        dados.registrar_recente(r"C:\b.7z");
        dados.registrar_recente(r"C:\a.zip");
        assert_eq!(dados.recentes, vec![r"C:\a.zip", r"C:\b.7z"]);
        dados.salvar_em(&caminho).unwrap();
        let lido = Dados::carregar_de(&caminho);
        assert_eq!(lido.recentes.len(), 2);
        assert_eq!(lido.formato_criacao, "zip");
        let _ = std::fs::remove_dir_all(&pasta);
    }
}
