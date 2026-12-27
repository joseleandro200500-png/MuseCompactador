//! Abrir, listar, extrair e testar arquivos compactados.
//!
//! Formatos de leitura: ZIP, 7Z, RAR/RAR5 (somente leitura, sem
//! senha), ISO (UDF e ISO9660/Joliet/Rock Ridge), TAR, TAR.GZ,
//! TAR.XZ, GZ e XZ. Criação fica em `criar.rs`
//! (ZIP, 7Z e TAR.GZ — .rar não é criado, formato proprietário).

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::{formatar_tamanho, fuso_local_segundos, unix_de_civil};

/// Teto de segurança contra zip-bomb: total extraído numa operação.
pub const LIMITE_TOTAL_EXTRAIDO: u64 = 64 * 1024 * 1024 * 1024;
/// Sentinelas que a interface reconhece para pedir a senha.
pub const ERRO_SENHA_NECESSARIA: &str = "SENHA_NECESSARIA";
pub const ERRO_SENHA_ERRADA: &str = "SENHA_ERRADA";

/// (item atual, bytes do item, tamanho do item, bytes totais,
/// total geral) — alimenta o diálogo estilo WinRAR: barra do
/// arquivo atual + barra "Processado".
pub type Progresso<'a> = &'a (dyn Fn(&str, u64, u64, u64, u64) + Sync);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Formato {
    Zip,
    SeteZ,
    Rar,
    Tar,
    TarGz,
    TarXz,
    Gz,
    Xz,
    Iso,
    /// Parte de arquivo dividido (.001, .002...): juntar antes.
    Parte,
}

impl Formato {
    pub fn nome(&self) -> &'static str {
        match self {
            Formato::Zip => "ZIP",
            Formato::SeteZ => "7Z",
            Formato::Rar => "RAR",
            Formato::Tar => "TAR",
            Formato::TarGz => "TAR.GZ",
            Formato::TarXz => "TAR.XZ",
            Formato::Gz => "GZ",
            Formato::Xz => "XZ",
            Formato::Iso => "ISO",
            Formato::Parte => "Parte dividida",
        }
    }

    /// Detecta pela extensão e, se ela não disser nada, pela assinatura.
    pub fn detectar(caminho: &Path) -> Option<Formato> {
        let nome = caminho
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let por_extensao = if nome.ends_with(".tar.gz") || nome.ends_with(".tgz") {
            Some(Formato::TarGz)
        } else if nome.ends_with(".tar.xz") || nome.ends_with(".txz") {
            Some(Formato::TarXz)
        } else if nome.ends_with(".tar") {
            Some(Formato::Tar)
        } else if [".zip", ".jar", ".apk", ".epub", ".cbz"]
            .iter()
            .any(|e| nome.ends_with(e))
        {
            Some(Formato::Zip)
        } else if nome.ends_with(".7z") {
            Some(Formato::SeteZ)
        } else if nome.ends_with(".rar") {
            Some(Formato::Rar)
        } else if nome.ends_with(".gz") || nome.ends_with(".gzip") {
            Some(Formato::Gz)
        } else if nome.ends_with(".xz") {
            Some(Formato::Xz)
        } else if nome.ends_with(".iso") {
            Some(Formato::Iso)
        } else if nome.len() > 4
            && nome.as_bytes()[nome.len() - 4] == b'.'
            && nome[nome.len() - 3..].chars().all(|c| c.is_ascii_digit())
        {
            Some(Formato::Parte)
        } else {
            None
        };
        por_extensao.or_else(|| Self::detectar_assinatura(caminho))
    }

    fn detectar_assinatura(caminho: &Path) -> Option<Formato> {
        let mut arquivo = File::open(caminho).ok()?;
        let mut cabeca = [0u8; 262];
        let lidos = arquivo.read(&mut cabeca).ok()?;
        let b = &cabeca[..lidos];
        if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
            Some(Formato::Zip)
        } else if b.starts_with(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C]) {
            Some(Formato::SeteZ)
        } else if b.starts_with(b"Rar!\x1a\x07") {
            Some(Formato::Rar)
        } else if b.starts_with(&[0x1F, 0x8B]) {
            Some(Formato::Gz)
        } else if b.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0x00]) {
            Some(Formato::Xz)
        } else if lidos >= 262 && &b[257..262] == b"ustar" {
            Some(Formato::Tar)
        } else if eh_iso(&mut arquivo) {
            Some(Formato::Iso)
        } else {
            None
        }
    }
}

/// ISO9660 tem "CD001" e UDF tem "BEA01"/"NSR02"/"NSR03" no
/// descritor do setor 16 (byte 32768 + 1).
fn eh_iso(arquivo: &mut File) -> bool {
    let mut setor = [0u8; 8];
    arquivo.seek(SeekFrom::Start(32768)).is_ok()
        && arquivo.read_exact(&mut setor).is_ok()
        && matches!(&setor[1..6], b"CD001" | b"BEA01" | b"NSR02" | b"NSR03")
}

#[derive(Debug, Clone)]
pub struct Entrada {
    /// Caminho dentro do arquivo, com `/` entre pastas.
    pub caminho: String,
    pub pasta: bool,
    pub tamanho: u64,
    pub compactado: Option<u64>,
    /// Unix UTC, quando o formato guarda a data.
    pub modificado: Option<i64>,
    pub metodo: String,
    pub criptografado: bool,
    pub link: bool,
}

impl Entrada {
    pub fn nome(&self) -> &str {
        self.caminho
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or(&self.caminho)
    }
}

#[derive(Debug, Clone)]
pub struct InfoArquivo {
    pub caminho: PathBuf,
    pub formato: Formato,
    pub entradas: Vec<Entrada>,
    pub tamanho_arquivo: u64,
    pub comentario: Option<String>,
    pub solido: bool,
    pub volumes: usize,
}

impl InfoArquivo {
    pub fn total_arquivos(&self) -> usize {
        self.entradas.iter().filter(|e| !e.pasta).count()
    }
    pub fn total_pastas(&self) -> usize {
        self.entradas.iter().filter(|e| e.pasta).count()
    }
    pub fn tamanho_total(&self) -> u64 {
        self.entradas.iter().map(|e| e.tamanho).sum()
    }
    pub fn tem_senha(&self) -> bool {
        self.entradas.iter().any(|e| e.criptografado)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Politica {
    Substituir,
    Pular,
    Renomear,
}

impl Politica {
    pub fn de_texto(texto: &str) -> Politica {
        match texto {
            "substituir" => Politica::Substituir,
            "pular" => Politica::Pular,
            _ => Politica::Renomear,
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct ResultadoExtracao {
    pub extraidos: usize,
    pub pulados: usize,
    pub bytes: u64,
    pub erros: Vec<String>,
    pub cancelado: bool,
    pub destino: PathBuf,
}

#[derive(Debug, Default, Clone)]
pub struct ResultadoTeste {
    pub ok: usize,
    pub erros: Vec<String>,
    pub cancelado: bool,
}

// ---------------------------------------------------------------------
// Caminho interno seguro (anti zip-slip)
// ---------------------------------------------------------------------

/// Converte o caminho de dentro do arquivo num caminho relativo
/// seguro: recusa absoluto, `..`, unidade (`C:`), fluxo alternativo
/// (`arquivo:stream`) e nomes reservados do Windows.
pub fn caminho_seguro(interno: &str) -> Result<PathBuf, String> {
    let mut resultado = PathBuf::new();
    for parte in interno.split(['/', '\\']) {
        let parte = parte.trim();
        if parte.is_empty() || parte == "." {
            continue;
        }
        if parte == ".." {
            return Err(format!("caminho inseguro no arquivo: {interno}"));
        }
        if parte.contains(':') || parte.chars().any(|c| (c as u32) < 32) {
            return Err(format!("nome inválido no arquivo: {interno}"));
        }
        let limpo = parte.trim_end_matches(['.', ' ']);
        if limpo.is_empty() {
            return Err(format!("nome inválido no arquivo: {interno}"));
        }
        let tronco = limpo.split('.').next().unwrap_or("").to_ascii_uppercase();
        if matches!(
            tronco.as_str(),
            "CON" | "PRN" | "AUX" | "NUL"
                | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9"
                | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
        ) {
            return Err(format!("nome reservado do Windows no arquivo: {interno}"));
        }
        resultado.push(limpo);
    }
    if resultado.as_os_str().is_empty() {
        return Err(format!("caminho vazio no arquivo: {interno}"));
    }
    Ok(resultado)
}

fn selecionado(caminho: &str, selecionados: &Option<HashSet<String>>) -> bool {
    match selecionados {
        None => true,
        Some(conjunto) => {
            if conjunto.contains(caminho) || conjunto.contains(caminho.trim_end_matches('/')) {
                return true;
            }
            // Pasta selecionada arrasta tudo que está dentro dela.
            conjunto.iter().any(|s| {
                let prefixo = format!("{}/", s.trim_end_matches('/'));
                caminho.starts_with(&prefixo)
            })
        }
    }
}

// ---------------------------------------------------------------------
// Contexto de extração/teste
// ---------------------------------------------------------------------

struct Contexto<'a> {
    destino: PathBuf,
    selecionados: Option<HashSet<String>>,
    politica: Politica,
    progresso: Progresso<'a>,
    cancelar: &'a AtomicBool,
    total: u64,
    feitos: u64,
    resultado: ResultadoExtracao,
    contador_temp: u64,
    tamanhos: std::collections::HashMap<String, u64>,
    /// Teste de integridade: lê tudo conferindo checksum, sem gravar.
    teste: bool,
}

impl<'a> Contexto<'a> {
    fn quer(&self, caminho: &str) -> bool {
        selecionado(caminho, &self.selecionados)
    }

    fn cancelado(&self) -> bool {
        self.cancelar.load(Ordering::Relaxed)
    }

    /// Resolve o destino final de uma entrada. `Ok(None)` = pular.
    fn destino_para(&mut self, interno: &str, pasta: bool) -> Result<Option<PathBuf>, String> {
        let relativo = caminho_seguro(interno)?;
        let destino = self.destino.join(&relativo);
        if pasta {
            return Ok(Some(destino));
        }
        if !destino.exists() && !destino.is_symlink() {
            return Ok(Some(destino));
        }
        match self.politica {
            Politica::Substituir => {
                if destino.is_dir() && !destino.is_symlink() {
                    return Err(format!(
                        "{} já existe como pasta; não substituí",
                        destino.display()
                    ));
                }
                Ok(Some(destino))
            }
            Politica::Pular => Ok(None),
            Politica::Renomear => {
                let pai = destino.parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let nome = destino
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let (tronco, extensao) = match nome.rfind('.') {
                    Some(pos) if pos > 0 => (nome[..pos].to_string(), nome[pos..].to_string()),
                    _ => (nome.clone(), String::new()),
                };
                for numero in 1..10_000 {
                    let candidato = pai.join(format!("{tronco} ({numero}){extensao}"));
                    if !candidato.exists() {
                        return Ok(Some(candidato));
                    }
                }
                Err(format!("não achei nome livre para {}", destino.display()))
            }
        }
    }

    /// Copia o leitor para o destino (via arquivo temporário ao lado,
    /// renomeado só no sucesso: uma falha não destrói o que já havia).
    fn escrever_arquivo(
        &mut self,
        interno: &str,
        leitor: &mut dyn Read,
        modificado: Option<i64>,
    ) -> Result<(), String> {
        if self.teste {
            let mut pia = io::sink();
            let bytes = self.copiar(interno, leitor, &mut pia)?;
            self.resultado.extraidos += 1;
            self.resultado.bytes += bytes;
            return Ok(());
        }
        let Some(destino) = self.destino_para(interno, false)? else {
            self.resultado.pulados += 1;
            return self.drenar(interno, leitor);
        };
        if let Some(pai) = destino.parent() {
            std::fs::create_dir_all(pai)
                .map_err(|e| format!("criar pasta {}: {e}", pai.display()))?;
        }
        self.contador_temp += 1;
        let temporario = destino.with_extension(format!(
            "tmp-muse-{}-{}",
            std::process::id(),
            self.contador_temp
        ));
        let resultado_copia = (|| -> Result<u64, String> {
            let arquivo_saida = criar_pre_alocado(
                &temporario,
                self.tamanhos.get(interno).copied().unwrap_or(0),
            )
            .map_err(|e| format!("criar {}: {e}", temporario.display()))?;
            let mut saida =
                std::io::BufWriter::with_capacity(4 * 1024 * 1024, arquivo_saida);
            let bytes = self.copiar(interno, leitor, &mut saida)?;
            saida
                .flush()
                .map_err(|e| format!("gravar {}: {e}", destino.display()))?;
            Ok(bytes)
        })();
        let bytes = match resultado_copia {
            Ok(bytes) => bytes,
            Err(erro) => {
                let _ = std::fs::remove_file(&temporario);
                return Err(erro);
            }
        };
        if destino.exists() || destino.is_symlink() {
            std::fs::remove_file(&destino)
                .map_err(|e| format!("substituir {}: {e}", destino.display()))?;
        }
        std::fs::rename(&temporario, &destino)
            .map_err(|e| format!("mover para {}: {e}", destino.display()))?;
        if let Some(unix) = modificado {
            definir_mtime(&destino, unix);
        }
        self.resultado.extraidos += 1;
        self.resultado.bytes += bytes;
        Ok(())
    }

    fn criar_pasta(&mut self, interno: &str) -> Result<(), String> {
        if self.teste {
            return Ok(());
        }
        if let Some(destino) = self.destino_para(interno, true)? {
            std::fs::create_dir_all(&destino)
                .map_err(|e| format!("criar pasta {}: {e}", destino.display()))?;
        }
        Ok(())
    }

    /// Lê e descarta (entrada pulada/não selecionada num formato
    /// sequencial como 7z sólido ou TAR precisa ser drenada).
    fn drenar(&mut self, interno: &str, leitor: &mut dyn Read) -> Result<(), String> {
        let mut pia = io::sink();
        self.copiar_sem_progresso(interno, leitor, &mut pia)?;
        Ok(())
    }

    fn copiar(
        &mut self,
        interno: &str,
        leitor: &mut dyn Read,
        saida: &mut dyn Write,
    ) -> Result<u64, String> {
        let mut buffer = vec![0u8; 4 * 1024 * 1024];
        let mut total: u64 = 0;
        let item_total = self.tamanhos.get(interno).copied().unwrap_or(0);
        loop {
            crate::aguardar_se_pausado(self.cancelar);
            if self.cancelado() {
                self.resultado.cancelado = true;
                return Err("cancelado pelo usuário".to_string());
            }
            let lidos = leitor
                .read(&mut buffer)
                .map_err(|e| format!("ler {interno}: {e}"))?;
            if lidos == 0 {
                break;
            }
            total += lidos as u64;
            if self.resultado.bytes + total > LIMITE_TOTAL_EXTRAIDO {
                return Err(format!(
                    "extração passou do limite de segurança de {} (possível zip-bomb); parei",
                    formatar_tamanho(LIMITE_TOTAL_EXTRAIDO)
                ));
            }
            saida
                .write_all(&buffer[..lidos])
                .map_err(|e| format!("gravar {interno}: {e}"))?;
            self.feitos += lidos as u64;
            (self.progresso)(interno, total, item_total, self.feitos, self.total);
        }
        Ok(total)
    }

    fn copiar_sem_progresso(
        &mut self,
        interno: &str,
        leitor: &mut dyn Read,
        saida: &mut dyn Write,
    ) -> Result<u64, String> {
        let mut buffer = vec![0u8; 4 * 1024 * 1024];
        let mut total: u64 = 0;
        loop {
            crate::aguardar_se_pausado(self.cancelar);
            if self.cancelado() {
                self.resultado.cancelado = true;
                return Err("cancelado pelo usuário".to_string());
            }
            let lidos = leitor
                .read(&mut buffer)
                .map_err(|e| format!("ler {interno}: {e}"))?;
            if lidos == 0 {
                break;
            }
            total += lidos as u64;
            saida
                .write_all(&buffer[..lidos])
                .map_err(|e| format!("gravar {interno}: {e}"))?;
        }
        Ok(total)
    }
}

// ---------------------------------------------------------------------
// Listar
// ---------------------------------------------------------------------

pub fn listar(caminho: &Path, senha: Option<&str>) -> Result<InfoArquivo, String> {
    let formato = Formato::detectar(caminho).ok_or_else(|| {
        format!(
            "não reconheci o formato de {} (abro ZIP, 7Z, RAR, ISO, TAR, TAR.GZ, TAR.XZ, GZ e XZ)",
            caminho.display()
        )
    })?;
    if formato == Formato::Parte {
        return Err(format!(
            "{} é uma parte de arquivo dividido. Use \"Juntar partes\" para remontar o arquivo original primeiro.",
            caminho.display()
        ));
    }
    let tamanho_arquivo = std::fs::metadata(caminho)
        .map(|m| m.len())
        .map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    let mut info = InfoArquivo {
        caminho: caminho.to_path_buf(),
        formato,
        entradas: Vec::new(),
        tamanho_arquivo,
        comentario: None,
        solido: false,
        volumes: 1,
    };
    match formato {
        Formato::Zip => listar_zip(caminho, &mut info)?,
        Formato::SeteZ => listar_7z(caminho, senha, &mut info)?,
        Formato::Rar => listar_rar(caminho, senha, &mut info)?,
        Formato::Tar | Formato::TarGz | Formato::TarXz => listar_tar(caminho, formato, &mut info)?,
        Formato::Gz | Formato::Xz => listar_simples(caminho, formato, &mut info)?,
        Formato::Iso => listar_iso(caminho, &mut info)?,
        Formato::Parte => unreachable!(),
    }
    Ok(info)
}

fn normalizar_nome(nome: &str) -> String {
    nome.replace('\\', "/")
}

fn listar_zip(caminho: &Path, info: &mut InfoArquivo) -> Result<(), String> {
    let arquivo = File::open(caminho).map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    let mut zip = zip::ZipArchive::new(arquivo)
        .map_err(|e| format!("{} não parece um ZIP válido: {e}", caminho.display()))?;
    let comentario = String::from_utf8_lossy(zip.comment()).trim().to_string();
    if !comentario.is_empty() {
        info.comentario = Some(comentario);
    }
    let fuso = fuso_local_segundos();
    for indice in 0..zip.len() {
        let entrada = zip
            .by_index_raw(indice)
            .map_err(|e| format!("ler item {indice} do ZIP: {e}"))?;
        let nome = entrada
            .name()
            .map(|n| n.into_owned())
            .unwrap_or_else(|_| String::from_utf8_lossy(entrada.name_raw()).into_owned());
        let modificado = entrada.last_modified().map(|data| {
            // ZIP guarda hora local (DOS): converte para UTC p/ exibir igual.
            unix_de_civil(
                data.year() as i64,
                data.month() as u32,
                data.day() as u32,
                data.hour() as u32,
                data.minute() as u32,
                data.second() as u32,
            ) - fuso
        });
        info.entradas.push(Entrada {
            caminho: normalizar_nome(&nome),
            pasta: entrada.is_dir(),
            tamanho: entrada.size(),
            compactado: Some(entrada.compressed_size()),
            modificado,
            metodo: entrada.compression().to_string(),
            criptografado: entrada.encrypted(),
            link: entrada.is_symlink(),
        });
    }
    Ok(())
}

fn listar_7z(caminho: &Path, senha: Option<&str>, info: &mut InfoArquivo) -> Result<(), String> {
    let senha_7z = sevenz_rust::Password::from(senha.unwrap_or(""));
    let arquivo = sevenz_rust::Archive::open_with_password(caminho, &senha_7z).map_err(|e| {
        match e {
            sevenz_rust::Error::PasswordRequired => ERRO_SENHA_NECESSARIA.to_string(),
            sevenz_rust::Error::MaybeBadPassword(_) => {
                if senha.is_some() {
                    ERRO_SENHA_ERRADA.to_string()
                } else {
                    ERRO_SENHA_NECESSARIA.to_string()
                }
            }
            outra => format!("{} não parece um 7Z válido: {outra}", caminho.display()),
        }
    })?;
    info.solido = arquivo.folders.len() < arquivo.files.iter().filter(|f| f.has_stream).count();
    for entrada in &arquivo.files {
        let modificado = if entrada.has_last_modified_date {
            let bruto = entrada.last_modified_date.to_raw();
            if bruto > 0 {
                Some((bruto / 10_000_000) as i64 - 11_644_473_600)
            } else {
                None
            }
        } else {
            None
        };
        info.entradas.push(Entrada {
            caminho: normalizar_nome(&entrada.name),
            pasta: entrada.is_directory,
            tamanho: entrada.size,
            compactado: Some(entrada.compressed_size),
            modificado,
            metodo: "LZMA2".to_string(),
            criptografado: false,
            link: entrada.has_windows_attributes && entrada.windows_attributes & 0x400 != 0,
        });
    }
    Ok(())
}

/// Opções de leitura RAR com a senha (quando houver) e os tetos de
/// segurança do app.
fn opcoes_rar<'a>(senha: Option<&'a str>) -> rars::ArchiveReadOptions<'a> {
    rars::ArchiveReadOptions::with_optional_password(senha.map(|s| s.as_bytes()))
        .with_max_total_output_bytes(LIMITE_TOTAL_EXTRAIDO)
        .with_max_member_output_bytes(LIMITE_TOTAL_EXTRAIDO)
}

/// Traduz o erro do rars: senha vira as sentinelas que a interface
/// reconhece para pedir a senha e retomar a operação.
fn erro_rar(erro: rars::Error, senha: Option<&str>, contexto: &str) -> String {
    match erro.kind() {
        rars::ErrorKind::PasswordRequired => ERRO_SENHA_NECESSARIA.to_string(),
        rars::ErrorKind::BadPassword => {
            if senha.is_some() {
                ERRO_SENHA_ERRADA.to_string()
            } else {
                ERRO_SENHA_NECESSARIA.to_string()
            }
        }
        _ => format!("{contexto}: {erro}"),
    }
}

fn abrir_rar(caminho: &Path, senha: Option<&str>) -> Result<rars::Archive, String> {
    rars::ArchiveReader::read_path_with_options(caminho, opcoes_rar(senha)).map_err(|e| {
        erro_rar(
            e,
            senha,
            &format!("{} não parece um RAR válido", caminho.display()),
        )
    })
}

/// Caminhos dos volumes seguintes que existem ao lado do primeiro.
fn volumes_seguintes(
    primeiro: &rars::Archive,
    caminho: &Path,
    senha: Option<&str>,
) -> Vec<PathBuf> {
    let mut seguintes = Vec::new();
    let mut atual_tem_proximo = primeiro.has_next_volume() == Some(true);
    let mut indice = 1usize;
    while atual_tem_proximo && indice < 10_000 {
        let Some(proximo) = primeiro.volume_path(caminho, indice) else {
            break;
        };
        if !proximo.exists() {
            break;
        }
        match abrir_rar(&proximo, senha) {
            Ok(arquivo) => {
                atual_tem_proximo = arquivo.has_next_volume() == Some(true);
                seguintes.push(proximo);
                indice += 1;
            }
            Err(_) => break,
        }
    }
    seguintes
}

fn entrada_rar(membro: &rars::ArchiveMember) -> Entrada {
    let meta = &membro.meta;
    Entrada {
        caminho: normalizar_nome(&meta.name_lossy()),
        pasta: meta.is_directory,
        tamanho: meta.unpacked_size,
        compactado: Some(meta.packed_size),
        modificado: meta.modification_time().map(|t| t.unix_seconds()),
        metodo: match meta.family {
            rars::ArchiveFamily::Rar13 => "RAR 1.3".to_string(),
            rars::ArchiveFamily::Rar15To40 => "RAR 4".to_string(),
            rars::ArchiveFamily::Rar50Plus => "RAR 5".to_string(),
            _ => "RAR".to_string(),
        },
        criptografado: meta.is_encrypted,
        link: meta.is_redirection,
    }
}

fn listar_rar(caminho: &Path, senha: Option<&str>, info: &mut InfoArquivo) -> Result<(), String> {
    let arquivo = abrir_rar(caminho, senha)?;
    info.solido = arquivo.is_solid();
    if let Ok(Some(comentario)) = arquivo.comment(senha.map(|s| s.as_bytes())) {
        let comentario = String::from_utf8_lossy(&comentario).trim().to_string();
        if !comentario.is_empty() {
            info.comentario = Some(comentario);
        }
    }
    for membro in arquivo.members() {
        info.entradas.push(entrada_rar(&membro));
    }
    // Multivolume: junta os membros dos volumes seguintes, sem
    // repetir o arquivo que continua de um volume para o outro.
    let seguintes = volumes_seguintes(&arquivo, caminho, senha);
    info.volumes = 1 + seguintes.len();
    for volume in &seguintes {
        if let Ok(arquivo_volume) = abrir_rar(volume, senha) {
            for membro in arquivo_volume.members() {
                if !membro.meta.is_split_before {
                    info.entradas.push(entrada_rar(&membro));
                }
            }
        }
    }
    Ok(())
}

fn leitor_tar(caminho: &Path, formato: Formato) -> Result<Box<dyn Read>, String> {
    let arquivo = File::open(caminho).map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    Ok(match formato {
        Formato::Tar => Box::new(arquivo),
        Formato::TarGz => Box::new(flate2::read::GzDecoder::new(arquivo)),
        Formato::TarXz => Box::new(lzma_rust2::XzReader::new(arquivo, true)),
        _ => unreachable!(),
    })
}

fn listar_tar(caminho: &Path, formato: Formato, info: &mut InfoArquivo) -> Result<(), String> {
    let leitor = leitor_tar(caminho, formato)?;
    let mut tar = tar::Archive::new(leitor);
    let entradas = tar
        .entries()
        .map_err(|e| format!("ler {}: {e}", caminho.display()))?;
    for entrada in entradas {
        let entrada = entrada.map_err(|e| format!("ler item do TAR: {e}"))?;
        let cabecalho = entrada.header();
        let nome = entrada
            .path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| String::from_utf8_lossy(&entrada.path_bytes()).into_owned());
        let tipo = cabecalho.entry_type();
        info.entradas.push(Entrada {
            caminho: normalizar_nome(&nome),
            pasta: tipo.is_dir(),
            tamanho: cabecalho.size().unwrap_or(0),
            compactado: None,
            modificado: cabecalho.mtime().ok().map(|m| m as i64),
            metodo: formato.nome().to_string(),
            criptografado: false,
            link: tipo.is_symlink() || tipo.is_hard_link(),
        });
    }
    Ok(())
}

/// GZ/XZ de um arquivo só: a entrada é o nome sem a extensão.
fn listar_simples(caminho: &Path, formato: Formato, info: &mut InfoArquivo) -> Result<(), String> {
    let nome = caminho
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "arquivo".to_string());
    let tamanho = match formato {
        Formato::Gz => {
            // Rodapé do GZIP: ISIZE (tamanho original mod 2^32).
            let mut arquivo = File::open(caminho).map_err(|e| e.to_string())?;
            let len = arquivo.metadata().map(|m| m.len()).unwrap_or(0);
            if len >= 4 {
                arquivo.seek(SeekFrom::Start(len - 4)).map_err(|e| e.to_string())?;
                let mut bytes = [0u8; 4];
                arquivo.read_exact(&mut bytes).map_err(|e| e.to_string())?;
                u32::from_le_bytes(bytes) as u64
            } else {
                0
            }
        }
        _ => 0,
    };
    info.entradas.push(Entrada {
        caminho: nome,
        pasta: false,
        tamanho,
        compactado: Some(info.tamanho_arquivo),
        modificado: None,
        metodo: formato.nome().to_string(),
        criptografado: false,
        link: false,
    });
    Ok(())
}

// ---------------------------------------------------------------------
// Extrair
// ---------------------------------------------------------------------

/// Extrai tudo (`selecionados = None`) ou só os caminhos internos
/// dados (pasta selecionada arrasta o conteúdo). Erros por item são
/// coletados em `erros`; a operação só aborta em erro fatal, senha
/// ou cancelamento.
pub fn extrair(
    caminho: &Path,
    senha: Option<&str>,
    destino: &Path,
    selecionados: Option<Vec<String>>,
    politica: Politica,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<ResultadoExtracao, String> {
    let info = listar(caminho, senha)?;
    std::fs::create_dir_all(destino)
        .map_err(|e| format!("criar pasta de destino {}: {e}", destino.display()))?;
    let conjunto: Option<HashSet<String>> = selecionados.map(|v| v.into_iter().collect());
    let total: u64 = info
        .entradas
        .iter()
        .filter(|e| !e.pasta && selecionado(&e.caminho, &conjunto))
        .map(|e| e.tamanho)
        .sum();
    // Senha conferida antes de extrair qualquer coisa.
    if info.tem_senha() && senha.is_none() && matches!(info.formato, Formato::Zip | Formato::Rar) {
        let algum_selecionado = info
            .entradas
            .iter()
            .any(|e| e.criptografado && selecionado(&e.caminho, &conjunto));
        if algum_selecionado {
            return Err(ERRO_SENHA_NECESSARIA.to_string());
        }
    }
    let mut ctx = Contexto {
        destino: destino.to_path_buf(),
        selecionados: conjunto,
        politica,
        progresso,
        cancelar,
        total,
        feitos: 0,
        resultado: ResultadoExtracao {
            destino: destino.to_path_buf(),
            ..Default::default()
        },
        contador_temp: 0,
        tamanhos: info
            .entradas
            .iter()
            .map(|e| (e.caminho.clone(), e.tamanho))
            .collect(),
        teste: false,
    };
    despachar(caminho, senha, &info, &mut ctx)?;
    Ok(ctx.resultado)
}

fn despachar(
    caminho: &Path,
    senha: Option<&str>,
    info: &InfoArquivo,
    ctx: &mut Contexto,
) -> Result<(), String> {
    match info.formato {
        Formato::Zip => extrair_zip(caminho, senha, ctx)?,
        Formato::SeteZ => extrair_7z(caminho, senha, ctx)?,
        Formato::Rar => extrair_rar(caminho, senha, ctx)?,
        Formato::Tar | Formato::TarGz | Formato::TarXz => {
            extrair_tar(caminho, info.formato, ctx)?
        }
        Formato::Gz | Formato::Xz => extrair_simples(caminho, info.formato, info, ctx)?,
        Formato::Iso => extrair_iso(caminho, ctx)?,
        Formato::Parte => unreachable!(),
    }
    Ok(())
}

fn extrair_zip(caminho: &Path, senha: Option<&str>, ctx: &mut Contexto) -> Result<(), String> {
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize};

    let arquivo = File::open(caminho).map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    let mut zip = zip::ZipArchive::new(arquivo)
        .map_err(|e| format!("{} não parece um ZIP válido: {e}", caminho.display()))?;
    // Confere a senha no primeiro item criptografado selecionado,
    // antes de gravar qualquer arquivo.
    if let Some(senha) = senha {
        for indice in 0..zip.len() {
            let (criptografado, nome) = {
                let entrada = zip.by_index_raw(indice).map_err(|e| e.to_string())?;
                (
                    entrada.encrypted(),
                    entrada.name().map(|n| n.into_owned()).unwrap_or_default(),
                )
            };
            if criptografado && ctx.quer(&normalizar_nome(&nome)) {
                match zip.by_index_decrypt(indice, senha.as_bytes()) {
                    Ok(_) => {}
                    Err(zip::result::ZipError::InvalidPassword) => {
                        return Err(ERRO_SENHA_ERRADA.to_string());
                    }
                    Err(e) => return Err(format!("abrir item criptografado: {e}")),
                }
                break;
            }
        }
    }

    // Planeja destinos em sequência; extrai em paralelo (cada item
    // do ZIP é independente, a descompressão usa todos os núcleos).
    struct TrabalhoZip {
        indice: usize,
        nome: String,
        tamanho: u64,
        criptografado: bool,
        modificado: Option<i64>,
        destino: Option<PathBuf>,
        temporario: Option<PathBuf>,
    }
    let fuso = fuso_local_segundos();
    let mut trabalhos: Vec<TrabalhoZip> = Vec::new();
    let mut planejados: HashSet<PathBuf> = HashSet::new();
    for indice in 0..zip.len() {
        let (nome, pasta, link, criptografado, modificado, tamanho) = {
            let entrada = zip.by_index_raw(indice).map_err(|e| e.to_string())?;
            let nome = entrada
                .name()
                .map(|n| n.into_owned())
                .unwrap_or_else(|_| String::from_utf8_lossy(entrada.name_raw()).into_owned());
            let modificado = entrada.last_modified().map(|data| {
                unix_de_civil(
                    data.year() as i64,
                    data.month() as u32,
                    data.day() as u32,
                    data.hour() as u32,
                    data.minute() as u32,
                    data.second() as u32,
                ) - fuso
            });
            (
                normalizar_nome(&nome),
                entrada.is_dir(),
                entrada.is_symlink(),
                entrada.encrypted(),
                modificado,
                entrada.size(),
            )
        };
        if !ctx.quer(&nome) {
            continue;
        }
        if link {
            ctx.resultado
                .erros
                .push(format!("{nome}: link simbólico não é criado (segurança)"));
            ctx.resultado.pulados += 1;
            continue;
        }
        if pasta {
            if let Err(erro) = ctx.criar_pasta(&nome) {
                ctx.resultado.erros.push(erro);
            }
            continue;
        }
        if criptografado && senha.is_none() {
            return Err(ERRO_SENHA_NECESSARIA.to_string());
        }
        if ctx.teste {
            trabalhos.push(TrabalhoZip {
                indice,
                nome,
                tamanho,
                criptografado,
                modificado,
                destino: None,
                temporario: None,
            });
            continue;
        }
        match ctx.destino_para(&nome, false) {
            Ok(Some(destino)) => {
                let destino = destino_planejado(destino, &mut planejados);
                if let Some(pai) = destino.parent() {
                    if let Err(erro) = std::fs::create_dir_all(pai) {
                        ctx.resultado
                            .erros
                            .push(format!("criar pasta {}: {erro}", pai.display()));
                        continue;
                    }
                }
                ctx.contador_temp += 1;
                let temporario = destino.with_extension(format!(
                    "tmp-muse-{}-{}",
                    std::process::id(),
                    ctx.contador_temp
                ));
                trabalhos.push(TrabalhoZip {
                    indice,
                    nome,
                    tamanho,
                    criptografado,
                    modificado,
                    destino: Some(destino),
                    temporario: Some(temporario),
                });
            }
            Ok(None) => ctx.resultado.pulados += 1,
            Err(erro) => ctx.resultado.erros.push(erro),
        }
    }
    drop(zip);

    let feitos = AtomicU64::new(ctx.feitos);
    let extraidos = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let erros: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let senha_errada = AtomicBool::new(false);
    let progresso = ctx.progresso;
    let total = ctx.total;
    let cancelar = ctx.cancelar;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads_extracao())
        .build()
        .map_err(|e| format!("criar threads de extração: {e}"))?;
    pool.install(|| {
        trabalhos
            .par_iter()
            .map_init(
                || {
                    File::open(caminho)
                        .ok()
                        .and_then(|arquivo| zip::ZipArchive::new(arquivo).ok())
                },
                |zip_local, trabalho| {
                    let nome = &trabalho.nome;
                    let resultado = (|| -> Result<u64, String> {
                        if cancelar.load(Ordering::Relaxed) {
                            return Err("cancelado pelo usuário".to_string());
                        }
                        let zip = zip_local
                            .as_mut()
                            .ok_or_else(|| format!("abrir {} de novo falhou", caminho.display()))?;
                        let mut entrada = if trabalho.criptografado {
                            match senha {
                                Some(senha) => {
                                    match zip.by_index_decrypt(trabalho.indice, senha.as_bytes())
                                    {
                                        Ok(entrada) => entrada,
                                        Err(zip::result::ZipError::InvalidPassword) => {
                                            senha_errada.store(true, Ordering::Relaxed);
                                            return Err(ERRO_SENHA_ERRADA.to_string());
                                        }
                                        Err(e) => return Err(format!("{nome}: {e}")),
                                    }
                                }
                                None => return Err(ERRO_SENHA_NECESSARIA.to_string()),
                            }
                        } else {
                            zip.by_index(trabalho.indice)
                                .map_err(|e| format!("{nome}: {e}"))?
                        };
                        let mut saida: Option<std::io::BufWriter<File>> =
                            match &trabalho.temporario {
                                Some(temporario) => Some(std::io::BufWriter::with_capacity(
                                    4 * 1024 * 1024,
                                    criar_pre_alocado(temporario, trabalho.tamanho)
                                        .map_err(|e| {
                                            format!("criar {}: {e}", temporario.display())
                                        })?,
                                )),
                                None => None,
                            };
                        let mut buffer = vec![0u8; 4 * 1024 * 1024];
                        let mut lido_total = 0u64;
                        loop {
                            crate::aguardar_se_pausado(cancelar);
                            if cancelar.load(Ordering::Relaxed) {
                                return Err("cancelado pelo usuário".to_string());
                            }
                            let n = entrada
                                .read(&mut buffer)
                                .map_err(|e| format!("ler {nome}: {e}"))?;
                            if n == 0 {
                                break;
                            }
                            if let Some(saida) = &mut saida {
                                saida
                                    .write_all(&buffer[..n])
                                    .map_err(|e| format!("gravar {nome}: {e}"))?;
                            }
                            lido_total += n as u64;
                            if bytes.load(Ordering::Relaxed) + lido_total > LIMITE_TOTAL_EXTRAIDO
                            {
                                return Err(format!(
                                    "extração passou do limite de segurança de {} (possível zip-bomb); parei",
                                    formatar_tamanho(LIMITE_TOTAL_EXTRAIDO)
                                ));
                            }
                            let agora = feitos.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                            (progresso)(nome, lido_total, trabalho.tamanho, agora, total);
                        }
                        if let Some(mut saida) = saida {
                            saida.flush().map_err(|e| format!("gravar {nome}: {e}"))?;
                        }
                        Ok(lido_total)
                    })();
                    match resultado {
                        Ok(lidos) => {
                            bytes.fetch_add(lidos, Ordering::Relaxed);
                            if let (Some(temporario), Some(destino)) =
                                (&trabalho.temporario, &trabalho.destino)
                            {
                                let publicar = (|| -> io::Result<()> {
                                    if destino.exists() || destino.is_symlink() {
                                        std::fs::remove_file(destino)?;
                                    }
                                    std::fs::rename(temporario, destino)
                                })();
                                match publicar {
                                    Ok(()) => {
                                        if let Some(unix) = trabalho.modificado {
                                            definir_mtime(destino, unix);
                                        }
                                        extraidos.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Err(erro) => {
                                        let _ = std::fs::remove_file(temporario);
                                        if let Ok(mut erros) = erros.lock() {
                                            erros.push(format!(
                                                "mover para {}: {erro}",
                                                destino.display()
                                            ));
                                        }
                                    }
                                }
                            } else {
                                extraidos.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        Err(erro) => {
                            if let Some(temporario) = &trabalho.temporario {
                                let _ = std::fs::remove_file(temporario);
                            }
                            if !cancelar.load(Ordering::Relaxed)
                                && erro != ERRO_SENHA_ERRADA
                                && erro != ERRO_SENHA_NECESSARIA
                            {
                                if let Ok(mut erros) = erros.lock() {
                                    erros.push(erro);
                                }
                            }
                        }
                    }
                },
            )
            .for_each(|()| ());
    });

    ctx.feitos = feitos.load(Ordering::Relaxed);
    ctx.resultado.extraidos += extraidos.load(Ordering::Relaxed);
    ctx.resultado.bytes += bytes.load(Ordering::Relaxed);
    if let Ok(erros) = erros.into_inner() {
        ctx.resultado.erros.extend(erros);
    }
    if senha_errada.load(Ordering::Relaxed) {
        return Err(ERRO_SENHA_ERRADA.to_string());
    }
    if ctx.cancelado() {
        ctx.resultado.cancelado = true;
    }
    Ok(())
}

fn extrair_7z(caminho: &Path, senha: Option<&str>, ctx: &mut Contexto) -> Result<(), String> {
    let senha_7z = sevenz_rust::Password::from(senha.unwrap_or(""));
    let mut leitor = sevenz_rust::SevenZReader::open(caminho, senha_7z).map_err(|e| match e {
        sevenz_rust::Error::PasswordRequired => ERRO_SENHA_NECESSARIA.to_string(),
        sevenz_rust::Error::MaybeBadPassword(_) => {
            if senha.is_some() {
                ERRO_SENHA_ERRADA.to_string()
            } else {
                ERRO_SENHA_NECESSARIA.to_string()
            }
        }
        outra => format!("abrir {}: {outra}", caminho.display()),
    })?;
    let resultado = leitor.for_each_entries(|entrada, dados| {
        let nome = normalizar_nome(&entrada.name);
        if ctx.cancelado() {
            ctx.resultado.cancelado = true;
            return Ok(false);
        }
        if !ctx.quer(&nome) {
            // Formato sequencial: precisa drenar mesmo pulando.
            let _ = ctx.drenar(&nome, dados);
            return Ok(true);
        }
        if entrada.is_directory {
            if let Err(erro) = ctx.criar_pasta(&nome) {
                ctx.resultado.erros.push(erro);
            }
            return Ok(true);
        }
        if entrada.has_windows_attributes && entrada.windows_attributes & 0x400 != 0 {
            ctx.resultado
                .erros
                .push(format!("{nome}: link simbólico não é criado (segurança)"));
            ctx.resultado.pulados += 1;
            let _ = ctx.drenar(&nome, dados);
            return Ok(true);
        }
        let modificado = if entrada.has_last_modified_date {
            let bruto = entrada.last_modified_date.to_raw();
            if bruto > 0 {
                Some((bruto / 10_000_000) as i64 - 11_644_473_600)
            } else {
                None
            }
        } else {
            None
        };
        if let Err(erro) = ctx.escrever_arquivo(&nome, dados, modificado) {
            if ctx.resultado.cancelado {
                return Ok(false);
            }
            ctx.resultado.erros.push(erro);
            // Se a escrita parou no meio, drena o resto do item para
            // não desalinhar os próximos do bloco sólido.
            let _ = ctx.drenar(&nome, dados);
        }
        Ok(true)
    });
    match resultado {
        Ok(()) => Ok(()),
        Err(sevenz_rust::Error::MaybeBadPassword(_)) if ctx.resultado.extraidos == 0 => {
            if senha.is_some() {
                Err(ERRO_SENHA_ERRADA.to_string())
            } else {
                Err(ERRO_SENHA_NECESSARIA.to_string())
            }
        }
        Err(e) => {
            if ctx.resultado.cancelado {
                Ok(())
            } else {
                Err(format!("extrair {}: {e}", caminho.display()))
            }
        }
    }
}

fn extrair_rar(caminho: &Path, senha: Option<&str>, ctx: &mut Contexto) -> Result<(), String> {
    let arquivo = abrir_rar(caminho, senha)?;
    let seguintes = volumes_seguintes(&arquivo, caminho, senha);
    // Sólido ou multivolume: uma passada só, em fluxo. Arquivo comum:
    // membro a membro, com progresso e cancelamento por byte.
    if arquivo.is_solid() || !seguintes.is_empty() {
        extrair_rar_fluxo(&arquivo, caminho, &seguintes, senha, ctx)
    } else {
        extrair_rar_membros(&arquivo, caminho, senha, ctx)
    }
}

fn extrair_rar_membros(
    arquivo: &rars::Archive,
    caminho: &Path,
    senha: Option<&str>,
    ctx: &mut Contexto,
) -> Result<(), String> {
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize};

    // Planeja destinos em sequência; extrai em paralelo (RAR não
    // sólido: cada membro descomprime independente, todos os núcleos).
    struct TrabalhoRar {
        indice: usize,
        nome: String,
        tamanho: u64,
        modificado: Option<i64>,
        destino: Option<PathBuf>,
        temporario: Option<PathBuf>,
    }
    let membros: Vec<rars::ArchiveMember> = arquivo.members().collect();
    let mut trabalhos: Vec<TrabalhoRar> = Vec::new();
    let mut planejados: HashSet<PathBuf> = HashSet::new();
    for (indice, membro) in membros.iter().enumerate() {
        let nome = normalizar_nome(&membro.meta.name_lossy());
        if !ctx.quer(&nome) {
            continue;
        }
        if membro.meta.is_directory {
            if let Err(erro) = ctx.criar_pasta(&nome) {
                ctx.resultado.erros.push(erro);
            }
            continue;
        }
        if membro.meta.is_redirection {
            ctx.resultado
                .erros
                .push(format!("{nome}: link não é criado (segurança)"));
            ctx.resultado.pulados += 1;
            continue;
        }
        let modificado = membro.meta.modification_time().map(|t| t.unix_seconds());
        if ctx.teste {
            trabalhos.push(TrabalhoRar {
                indice,
                nome,
                tamanho: membro.meta.unpacked_size,
                modificado,
                destino: None,
                temporario: None,
            });
            continue;
        }
        match ctx.destino_para(&nome, false) {
            Ok(Some(destino)) => {
                let destino = destino_planejado(destino, &mut planejados);
                if let Some(pai) = destino.parent() {
                    if let Err(erro) = std::fs::create_dir_all(pai) {
                        ctx.resultado
                            .erros
                            .push(format!("criar pasta {}: {erro}", pai.display()));
                        continue;
                    }
                }
                ctx.contador_temp += 1;
                let temporario = destino.with_extension(format!(
                    "tmp-muse-{}-{}",
                    std::process::id(),
                    ctx.contador_temp
                ));
                trabalhos.push(TrabalhoRar {
                    indice,
                    nome,
                    tamanho: membro.meta.unpacked_size,
                    modificado,
                    destino: Some(destino),
                    temporario: Some(temporario),
                });
            }
            Ok(None) => ctx.resultado.pulados += 1,
            Err(erro) => ctx.resultado.erros.push(erro),
        }
    }

    let feitos = AtomicU64::new(ctx.feitos);
    let extraidos = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let erros: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let senha_falhou = AtomicBool::new(false);
    let progresso = ctx.progresso;
    let total = ctx.total;
    let cancelar = ctx.cancelar;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads_extracao())
        .build()
        .map_err(|e| format!("criar threads de extração: {e}"))?;
    pool.install(|| {
        trabalhos
            .par_iter()
            .map_init(
                || abrir_rar(caminho, senha).ok(),
                |arquivo_local, trabalho| {
                    let nome = &trabalho.nome;
                    let resultado = (|| -> Result<u64, String> {
                        if cancelar.load(Ordering::Relaxed) {
                            return Err("cancelado pelo usuário".to_string());
                        }
                        let arquivo = arquivo_local
                            .as_ref()
                            .ok_or_else(|| format!("abrir {} de novo falhou", caminho.display()))?;
                        let mut leitor = arquivo
                            .open_member(trabalho.indice, opcoes_rar(senha))
                            .map_err(|e| erro_rar(e, senha, &format!("extrair {nome}")))?;
                        let mut saida: Option<std::io::BufWriter<File>> =
                            match &trabalho.temporario {
                                Some(temporario) => Some(std::io::BufWriter::with_capacity(
                                    4 * 1024 * 1024,
                                    criar_pre_alocado(temporario, trabalho.tamanho)
                                        .map_err(|e| {
                                            format!("criar {}: {e}", temporario.display())
                                        })?,
                                )),
                                None => None,
                            };
                        let mut buffer = vec![0u8; 4 * 1024 * 1024];
                        let mut lido_total = 0u64;
                        loop {
                            crate::aguardar_se_pausado(cancelar);
                            if cancelar.load(Ordering::Relaxed) {
                                return Err("cancelado pelo usuário".to_string());
                            }
                            let n = leitor
                                .read(&mut buffer)
                                .map_err(|e| format!("ler {nome}: {e}"))?;
                            if n == 0 {
                                break;
                            }
                            if let Some(saida) = &mut saida {
                                saida
                                    .write_all(&buffer[..n])
                                    .map_err(|e| format!("gravar {nome}: {e}"))?;
                            }
                            lido_total += n as u64;
                            if bytes.load(Ordering::Relaxed) + lido_total > LIMITE_TOTAL_EXTRAIDO
                            {
                                return Err(format!(
                                    "extração passou do limite de segurança de {} (possível zip-bomb); parei",
                                    formatar_tamanho(LIMITE_TOTAL_EXTRAIDO)
                                ));
                            }
                            let agora = feitos.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                            (progresso)(nome, lido_total, trabalho.tamanho, agora, total);
                        }
                        if let Some(mut saida) = saida {
                            saida.flush().map_err(|e| format!("gravar {nome}: {e}"))?;
                        }
                        Ok(lido_total)
                    })();
                    match resultado {
                        Ok(lidos) => {
                            bytes.fetch_add(lidos, Ordering::Relaxed);
                            if let (Some(temporario), Some(destino)) =
                                (&trabalho.temporario, &trabalho.destino)
                            {
                                let publicar = (|| -> io::Result<()> {
                                    if destino.exists() || destino.is_symlink() {
                                        std::fs::remove_file(destino)?;
                                    }
                                    std::fs::rename(temporario, destino)
                                })();
                                match publicar {
                                    Ok(()) => {
                                        if let Some(unix) = trabalho.modificado {
                                            definir_mtime(destino, unix);
                                        }
                                        extraidos.fetch_add(1, Ordering::Relaxed);
                                    }
                                    Err(erro) => {
                                        let _ = std::fs::remove_file(temporario);
                                        if let Ok(mut erros) = erros.lock() {
                                            erros.push(format!(
                                                "mover para {}: {erro}",
                                                destino.display()
                                            ));
                                        }
                                    }
                                }
                            } else {
                                extraidos.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        Err(erro) => {
                            if let Some(temporario) = &trabalho.temporario {
                                let _ = std::fs::remove_file(temporario);
                            }
                            if erro == ERRO_SENHA_NECESSARIA || erro == ERRO_SENHA_ERRADA {
                                senha_falhou.store(true, Ordering::Relaxed);
                            } else if !cancelar.load(Ordering::Relaxed) {
                                if let Ok(mut erros) = erros.lock() {
                                    erros.push(erro);
                                }
                            }
                        }
                    }
                },
            )
            .for_each(|()| ());
    });

    ctx.feitos = feitos.load(Ordering::Relaxed);
    ctx.resultado.extraidos += extraidos.load(Ordering::Relaxed);
    ctx.resultado.bytes += bytes.load(Ordering::Relaxed);
    if let Ok(erros) = erros.into_inner() {
        ctx.resultado.erros.extend(erros);
    }
    if senha_falhou.load(Ordering::Relaxed) {
        return Err(if senha.is_some() {
            ERRO_SENHA_ERRADA.to_string()
        } else {
            ERRO_SENHA_NECESSARIA.to_string()
        });
    }
    if ctx.cancelado() {
        ctx.resultado.cancelado = true;
    }
    Ok(())
}

/// Estado compartilhado com os escritores da extração em fluxo.
#[derive(Default)]
struct EstadoRar {
    feitos: u64,
    extraidos: usize,
    pulados: usize,
    bytes: u64,
    erros: Vec<String>,
    temporarios: Vec<PathBuf>,
}

/// Escritor de um membro na extração em fluxo: grava no temporário
/// ao lado do destino e só renomeia no `flush`, que o rars chama
/// depois que o checksum do membro confere.
struct EscritorRar {
    arquivo: Option<File>,
    temporario: Option<PathBuf>,
    destino: Option<PathBuf>,
    modificado: Option<i64>,
    estado: std::rc::Rc<std::cell::RefCell<EstadoRar>>,
    bytes: u64,
}

impl Write for EscritorRar {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let escritos = match &mut self.arquivo {
            Some(arquivo) => arquivo.write(buffer)?,
            None => buffer.len(),
        };
        self.bytes += escritos as u64;
        self.estado.borrow_mut().feitos += escritos as u64;
        Ok(escritos)
    }

    fn flush(&mut self) -> io::Result<()> {
        if let Some(mut arquivo) = self.arquivo.take() {
            arquivo.flush()?;
            drop(arquivo);
            if let (Some(temporario), Some(destino)) =
                (self.temporario.take(), self.destino.take())
            {
                if destino.exists() || destino.is_symlink() {
                    std::fs::remove_file(&destino)?;
                }
                std::fs::rename(&temporario, &destino)?;
                if let Some(unix) = self.modificado {
                    definir_mtime(&destino, unix);
                }
            }
        }
        let mut estado = self.estado.borrow_mut();
        estado.extraidos += 1;
        estado.bytes += self.bytes;
        Ok(())
    }
}

fn extrair_rar_fluxo(
    arquivo: &rars::Archive,
    caminho: &Path,
    seguintes: &[PathBuf],
    senha: Option<&str>,
    ctx: &mut Contexto,
) -> Result<(), String> {
    use std::cell::RefCell;
    use std::rc::Rc;

    let estado = Rc::new(RefCell::new(EstadoRar {
        feitos: ctx.feitos,
        ..Default::default()
    }));
    let erros_membros: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let tratador = |membro: &rars::ArchiveMember, erro: &rars::Error| {
        // Senha errada não é erro de um membro só: aborta tudo.
        if matches!(
            erro.kind(),
            rars::ErrorKind::PasswordRequired | rars::ErrorKind::BadPassword
        ) {
            return Ok(rars::ExtractionErrorAction::Abort);
        }
        if let Ok(mut erros) = erros_membros.lock() {
            erros.push(format!(
                "{}: {erro}",
                normalizar_nome(&membro.meta.name_lossy())
            ));
        }
        Ok(rars::ExtractionErrorAction::Continue)
    };
    let opcoes = opcoes_rar(senha).with_member_error_handler(&tratador);
    let volumes = seguintes.iter().map(|volume| {
        rars::ArchiveReader::read_path_with_options(volume, opcoes_rar(senha))
    });
    let estado_abrir = estado.clone();
    let resultado = arquivo.extract_with_volumes(volumes, opcoes, |meta| {
        let nome = normalizar_nome(&meta.name_lossy());
        let sink = |estado: &Rc<RefCell<EstadoRar>>| -> Box<dyn Write> {
            Box::new(EscritorRar {
                arquivo: None,
                temporario: None,
                destino: None,
                modificado: None,
                estado: estado.clone(),
                bytes: 0,
            })
        };
        if ctx.cancelado() {
            ctx.resultado.cancelado = true;
            return Err(rars::Error::from(io::Error::new(
                io::ErrorKind::Interrupted,
                "cancelado pelo usuário",
            )));
        }
        if !ctx.quer(&nome) {
            // Não selecionado: drena sem gravar (sólido precisa) e
            // não conta como extraído. O EscritorRar sem arquivo só
            // contaria no flush; por isso aqui vai uma pia comum.
            return Ok(Box::new(io::sink()) as Box<dyn Write>);
        }
        if meta.is_directory {
            if let Err(erro) = ctx.criar_pasta(&nome) {
                estado_abrir.borrow_mut().erros.push(erro);
            }
            return Ok(Box::new(io::sink()) as Box<dyn Write>);
        }
        (ctx.progresso)(&nome, 0, 0, estado_abrir.borrow().feitos, ctx.total);
        if ctx.teste {
            return Ok(sink(&estado_abrir));
        }
        match ctx.destino_para(&nome, false) {
            Ok(Some(destino)) => {
                if let Some(pai) = destino.parent() {
                    if let Err(erro) = std::fs::create_dir_all(pai) {
                        estado_abrir
                            .borrow_mut()
                            .erros
                            .push(format!("criar pasta {}: {erro}", pai.display()));
                        return Ok(Box::new(io::sink()) as Box<dyn Write>);
                    }
                }
                ctx.contador_temp += 1;
                let temporario = destino.with_extension(format!(
                    "tmp-muse-{}-{}",
                    std::process::id(),
                    ctx.contador_temp
                ));
                match File::create(&temporario) {
                    Ok(arquivo_saida) => {
                        estado_abrir
                            .borrow_mut()
                            .temporarios
                            .push(temporario.clone());
                        Ok(Box::new(EscritorRar {
                            arquivo: Some(arquivo_saida),
                            temporario: Some(temporario),
                            destino: Some(destino),
                            modificado: meta.modified.map(|t| t.unix_seconds()),
                            estado: estado_abrir.clone(),
                            bytes: 0,
                        }) as Box<dyn Write>)
                    }
                    Err(erro) => {
                        estado_abrir
                            .borrow_mut()
                            .erros
                            .push(format!("criar {}: {erro}", temporario.display()));
                        Ok(Box::new(io::sink()) as Box<dyn Write>)
                    }
                }
            }
            Ok(None) => {
                estado_abrir.borrow_mut().pulados += 1;
                Ok(Box::new(io::sink()) as Box<dyn Write>)
            }
            Err(erro) => {
                estado_abrir.borrow_mut().erros.push(erro);
                Ok(Box::new(io::sink()) as Box<dyn Write>)
            }
        }
    });

    let estado = estado.borrow();
    // Temporário que não foi renomeado = membro que falhou: apaga.
    for temporario in &estado.temporarios {
        if temporario.exists() {
            let _ = std::fs::remove_file(temporario);
        }
    }
    ctx.feitos = estado.feitos;
    ctx.resultado.extraidos += estado.extraidos;
    ctx.resultado.pulados += estado.pulados;
    ctx.resultado.bytes += estado.bytes;
    ctx.resultado.erros.extend(estado.erros.iter().cloned());
    drop(estado);
    if let Ok(erros) = erros_membros.into_inner() {
        ctx.resultado.erros.extend(erros);
    }
    (ctx.progresso)("", 0, 0, ctx.feitos, ctx.total);
    match resultado {
        Ok(()) => Ok(()),
        Err(erro) => {
            if ctx.resultado.cancelado {
                return Ok(());
            }
            let traduzido = erro_rar(erro, senha, &format!("extrair {}", caminho.display()));
            if traduzido == ERRO_SENHA_NECESSARIA || traduzido == ERRO_SENHA_ERRADA {
                Err(traduzido)
            } else {
                ctx.resultado.erros.push(traduzido);
                Ok(())
            }
        }
    }
}

fn extrair_tar(caminho: &Path, formato: Formato, ctx: &mut Contexto) -> Result<(), String> {
    let leitor = leitor_tar(caminho, formato)?;
    let mut tar = tar::Archive::new(leitor);
    let entradas = tar
        .entries()
        .map_err(|e| format!("ler {}: {e}", caminho.display()))?;
    for entrada in entradas {
        if ctx.cancelado() {
            ctx.resultado.cancelado = true;
            break;
        }
        let mut entrada = match entrada {
            Ok(e) => e,
            Err(e) => {
                ctx.resultado.erros.push(format!("item do TAR: {e}"));
                continue;
            }
        };
        let nome = entrada
            .path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| String::from_utf8_lossy(&entrada.path_bytes()).into_owned());
        let nome = normalizar_nome(&nome);
        let tipo = entrada.header().entry_type();
        let modificado = entrada.header().mtime().ok().map(|m| m as i64);
        if !ctx.quer(&nome) {
            let _ = ctx.drenar(&nome, &mut entrada);
            continue;
        }
        if tipo.is_dir() {
            if let Err(erro) = ctx.criar_pasta(&nome) {
                ctx.resultado.erros.push(erro);
            }
            continue;
        }
        if tipo.is_symlink() || tipo.is_hard_link() {
            ctx.resultado
                .erros
                .push(format!("{nome}: link não é criado (segurança)"));
            ctx.resultado.pulados += 1;
            let _ = ctx.drenar(&nome, &mut entrada);
            continue;
        }
        if !tipo.is_file() {
            let _ = ctx.drenar(&nome, &mut entrada);
            continue;
        }
        if let Err(erro) = ctx.escrever_arquivo(&nome, &mut entrada, modificado) {
            if ctx.resultado.cancelado {
                break;
            }
            ctx.resultado.erros.push(erro);
            let _ = ctx.drenar(&nome, &mut entrada);
        }
    }
    Ok(())
}

fn extrair_simples(
    caminho: &Path,
    formato: Formato,
    info: &InfoArquivo,
    ctx: &mut Contexto,
) -> Result<(), String> {
    let nome = info
        .entradas
        .first()
        .map(|e| e.caminho.clone())
        .unwrap_or_else(|| "arquivo".to_string());
    if !ctx.quer(&nome) {
        return Ok(());
    }
    let arquivo = File::open(caminho).map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    let mut leitor: Box<dyn Read> = match formato {
        Formato::Gz => Box::new(flate2::read::GzDecoder::new(arquivo)),
        Formato::Xz => Box::new(lzma_rust2::XzReader::new(arquivo, true)),
        _ => unreachable!(),
    };
    ctx.escrever_arquivo(&nome, &mut leitor, None)
        .map_err(|e| e)?;
    Ok(())
}

// ---------------------------------------------------------------------
// Testar integridade
// ---------------------------------------------------------------------

/// Lê todos os arquivos até o fim conferindo os checksums que cada
/// formato guarda (CRC do ZIP/RAR, CRC do 7Z, estrutura do TAR).
pub fn testar(
    caminho: &Path,
    senha: Option<&str>,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<ResultadoTeste, String> {
    let info = listar(caminho, senha)?;
    if info.tem_senha() && senha.is_none() && matches!(info.formato, Formato::Zip | Formato::Rar) {
        return Err(ERRO_SENHA_NECESSARIA.to_string());
    }
    let total: u64 = info
        .entradas
        .iter()
        .filter(|e| !e.pasta)
        .map(|e| e.tamanho)
        .sum();
    let mut ctx = Contexto {
        destino: PathBuf::new(),
        selecionados: None,
        politica: Politica::Substituir,
        progresso,
        cancelar,
        total,
        feitos: 0,
        resultado: ResultadoExtracao::default(),
        contador_temp: 0,
        tamanhos: info
            .entradas
            .iter()
            .map(|e| (e.caminho.clone(), e.tamanho))
            .collect(),
        teste: true,
    };
    despachar(caminho, senha, &info, &mut ctx)?;
    Ok(ResultadoTeste {
        ok: ctx.resultado.extraidos,
        erros: ctx.resultado.erros,
        cancelado: ctx.resultado.cancelado,
    })
}

/// Extrai um único item para `destino_arquivo` (usado para abrir um
/// arquivo de dentro do compactado com o programa padrão do Windows).
pub fn extrair_um(
    caminho: &Path,
    senha: Option<&str>,
    item: &str,
    destino_arquivo: &Path,
    cancelar: &AtomicBool,
) -> Result<PathBuf, String> {
    let pai = destino_arquivo
        .parent()
        .ok_or_else(|| "destino sem pasta".to_string())?;
    let resultado = extrair(
        caminho,
        senha,
        pai,
        Some(vec![item.to_string()]),
        Politica::Substituir,
        &|_, _, _, _, _| {},
        cancelar,
    )?;
    if resultado.cancelado {
        return Err("cancelado pelo usuário".to_string());
    }
    if let Some(erro) = resultado.erros.first() {
        return Err(erro.clone());
    }
    if resultado.extraidos == 0 {
        return Err(format!("item {item} não foi extraído"));
    }
    // A extração grava com o caminho interno; devolve onde ele ficou.
    let relativo = caminho_seguro(item)?;
    Ok(pai.join(relativo))
}


/// Restaura a data de modificação do arquivo extraído (melhor esforço).
fn definir_mtime(caminho: &Path, unix: i64) {
    if unix < 0 {
        return;
    }
    let quando = std::time::UNIX_EPOCH + std::time::Duration::from_secs(unix as u64);
    let tempos = std::fs::FileTimes::new().set_modified(quando);
    let _ = std::fs::set_times(caminho, tempos);
}



// ---------------------------------------------------------------------
// ISO: UDF (ISO do Windows, arquivo > 4 GB) e ISO9660/Joliet/Rock Ridge
// ---------------------------------------------------------------------

/// Fonte posicional para o leitor UDF, sem carregar a imagem na RAM.
/// Leitura posicional do sistema (sem seek compartilhado): várias
/// threads extraem ao mesmo tempo sem travar umas às outras e sem
/// matar o cache de leitura antecipada do Windows.
struct FonteArquivo {
    arquivo: File,
    tamanho: u64,
}

impl FonteArquivo {
    fn nova(arquivo: File, tamanho: u64) -> FonteArquivo {
        FonteArquivo { arquivo, tamanho }
    }
}

impl libmkiso::ReadAt for FonteArquivo {
    fn len(&self) -> u64 {
        self.tamanho
    }
    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let mut lidos = 0usize;
        while lidos < buffer.len() {
            #[cfg(unix)]
            let resultado = {
                use std::os::unix::fs::FileExt;
                self.arquivo
                    .read_at(&mut buffer[lidos..], offset + lidos as u64)
            };
            #[cfg(windows)]
            let resultado = {
                use std::os::windows::fs::FileExt;
                self.arquivo
                    .seek_read(&mut buffer[lidos..], offset + lidos as u64)
            };
            match resultado {
                Ok(0) => break,
                Ok(n) => lidos += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(lidos)
    }
}

enum LeitorIso {
    Udf(libmkiso::UdfReader<'static>),
    Iso9660(libmkiso::IsoReader<File>),
}

struct ItemIso {
    indice: usize,
    caminho: String,
    pasta: bool,
    tamanho: u64,
    link: bool,
}

/// Abre a imagem preferindo UDF (é ele que guarda os tamanhos reais
/// num ISO do Windows); sem UDF, cai para ISO9660 com Rock Ridge,
/// depois Joliet (nomes longos), depois o namespace primário.
fn abrir_iso(caminho: &Path) -> Result<LeitorIso, String> {
    let tamanho = std::fs::metadata(caminho)
        .map(|m| m.len())
        .map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    if let Ok(arquivo) = File::open(caminho) {
        let fonte = FonteArquivo::nova(arquivo, tamanho);
        let limites = libmkiso::UdfLimits {
            max_entries: 1_000_000,
            max_metadata_bytes: 64 << 20,
            max_entry_bytes: 128 << 30,
            max_total_bytes: 256 << 30,
            max_input_bytes: 256 << 30,
            max_nesting_depth: 128,
        };
        if let Ok(leitor) = libmkiso::UdfReader::open_source(fonte, limites) {
            let tem_itens = leitor.entries().iter().any(|e| {
                matches!(
                    e.kind,
                    libmkiso::UdfEntryKind::File | libmkiso::UdfEntryKind::Directory
                )
            });
            if tem_itens {
                return Ok(LeitorIso::Udf(leitor));
            }
        }
    }
    let arquivo = File::open(caminho).map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    let opcoes = libmkiso::IsoReadOptions {
        namespace: libmkiso::IsoNamespace::PreferRockRidge,
        limits: libmkiso::IsoLimits {
            max_entries: 1_000_000,
            max_metadata_bytes: 64 << 20,
            max_nesting_depth: 128,
        },
    };
    libmkiso::IsoReader::open_with_options(arquivo, opcoes)
        .map(LeitorIso::Iso9660)
        .map_err(|e| format!("{} não parece um ISO válido (UDF/ISO9660): {e}", caminho.display()))
}

fn itens_iso(leitor: &LeitorIso) -> Vec<ItemIso> {
    let mut itens = Vec::new();
    match leitor {
        LeitorIso::Udf(udf) => {
            for (indice, entrada) in udf.entries().iter().enumerate() {
                if !matches!(
                    entrada.kind,
                    libmkiso::UdfEntryKind::File
                        | libmkiso::UdfEntryKind::Directory
                        | libmkiso::UdfEntryKind::SymbolicLink
                ) {
                    continue;
                }
                let caminho = entrada.name.trim_start_matches('/').to_string();
                if caminho.is_empty() {
                    continue;
                }
                itens.push(ItemIso {
                    indice,
                    caminho,
                    pasta: entrada.directory,
                    tamanho: entrada.size,
                    link: entrada.kind == libmkiso::UdfEntryKind::SymbolicLink,
                });
            }
        }
        LeitorIso::Iso9660(iso) => {
            for (indice, entrada) in iso.entries().iter().enumerate() {
                let caminho = entrada.name.trim_start_matches('/').to_string();
                if caminho.is_empty() {
                    continue;
                }
                itens.push(ItemIso {
                    indice,
                    caminho,
                    pasta: entrada.directory,
                    tamanho: entrada.size,
                    link: entrada.link_target.is_some(),
                });
            }
        }
    }
    itens
}

fn listar_iso(caminho: &Path, info: &mut InfoArquivo) -> Result<(), String> {
    let leitor = abrir_iso(caminho)?;
    let metodo = match &leitor {
        LeitorIso::Udf(_) => "UDF",
        LeitorIso::Iso9660(_) => "ISO9660",
    };
    for item in itens_iso(&leitor) {
        info.entradas.push(Entrada {
            caminho: item.caminho,
            pasta: item.pasta,
            tamanho: if item.pasta { 0 } else { item.tamanho },
            compactado: Some(item.tamanho),
            modificado: None,
            metodo: metodo.to_string(),
            criptografado: false,
            link: item.link,
        });
    }
    Ok(())
}

/// Leitor sequencial sobre os extents de um arquivo ISO9660.
struct LeitorExtents<'a> {
    arquivo: File,
    extents: &'a [libmkiso::IsoExtent],
    atual: usize,
    posicao_no_extent: u64,
}

impl Read for LeitorExtents<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.atual < self.extents.len() {
            let extent = self.extents[self.atual];
            if self.posicao_no_extent >= extent.size {
                self.atual += 1;
                self.posicao_no_extent = 0;
                continue;
            }
            self.arquivo
                .seek(SeekFrom::Start(extent.offset + self.posicao_no_extent))?;
            let restante = (extent.size - self.posicao_no_extent) as usize;
            let limite = restante.min(buffer.len());
            let lidos = self.arquivo.read(&mut buffer[..limite])?;
            if lidos == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "ISO truncado no meio do arquivo",
                ));
            }
            self.posicao_no_extent += lidos as u64;
            return Ok(lidos);
        }
        Ok(0)
    }
}

/// Quantas threads de extração: todos os núcleos, com teto para
/// não transformar o disco numa bagunça de buscas.
/// Cria o arquivo temporário já no tamanho final: o NTFS reserva
/// o espaço de uma vez (menos fragmentação e menos trabalho de
/// metadados durante a gravação — ajuda NVMe QLC saturado).
fn criar_pre_alocado(caminho: &Path, tamanho: u64) -> io::Result<File> {
    let arquivo = File::create(caminho)?;
    if tamanho > 0 {
        let _ = arquivo.set_len(tamanho);
    }
    Ok(arquivo)
}

fn threads_extracao() -> usize {
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 8)
}

/// Destino livre considerando também os destinos já planejados
/// (a extração paralela resolve todos antes de gravar).
fn destino_planejado(destino: PathBuf, planejados: &mut HashSet<PathBuf>) -> PathBuf {
    if planejados.insert(destino.clone()) {
        return destino;
    }
    let pai = destino.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let nome = destino
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (tronco, extensao) = match nome.rfind('.') {
        Some(pos) if pos > 0 => (&nome[..pos], &nome[pos..]),
        _ => (nome.as_str(), ""),
    };
    for numero in 1..10_000 {
        let candidato = pai.join(format!("{tronco} ({numero}){extensao}"));
        if planejados.insert(candidato.clone()) {
            return candidato;
        }
    }
    destino
}

struct TrabalhoIso {
    item: ItemIso,
    destino: Option<PathBuf>,
    temporario: Option<PathBuf>,
    pedacos_restantes: std::sync::atomic::AtomicUsize,
    falhou: AtomicBool,
}

/// Extração de ISO paralela: vários arquivos ao mesmo tempo e
/// arquivo grande dividido em pedaços de 16 MB entre os núcleos.
/// Destinos e políticas são resolvidos antes, em sequência; cada
/// arquivo grava num temporário e só é renomeado quando todos os
/// pedaços dele terminam bem.
fn extrair_iso(caminho: &Path, ctx: &mut Contexto) -> Result<(), String> {
    use rayon::prelude::*;
    use std::sync::atomic::{AtomicU64, AtomicUsize};

    let leitor = abrir_iso(caminho)?;
    let mut trabalhos: Vec<TrabalhoIso> = Vec::new();
    let mut planejados: HashSet<PathBuf> = HashSet::new();
    for item in itens_iso(&leitor) {
        if !ctx.quer(&item.caminho) {
            continue;
        }
        if item.pasta {
            if let Err(erro) = ctx.criar_pasta(&item.caminho) {
                ctx.resultado.erros.push(erro);
            }
            continue;
        }
        if item.link {
            ctx.resultado.erros.push(format!(
                "{} é um link simbólico; por segurança, links não são criados",
                item.caminho
            ));
            continue;
        }
        if ctx.teste {
            trabalhos.push(TrabalhoIso {
                item,
                destino: None,
                temporario: None,
                pedacos_restantes: AtomicUsize::new(0),
                falhou: AtomicBool::new(false),
            });
            continue;
        }
        match ctx.destino_para(&item.caminho, false) {
            Ok(Some(destino)) => {
                let destino = destino_planejado(destino, &mut planejados);
                if let Some(pai) = destino.parent() {
                    if let Err(erro) = std::fs::create_dir_all(pai) {
                        ctx.resultado
                            .erros
                            .push(format!("criar pasta {}: {erro}", pai.display()));
                        continue;
                    }
                }
                ctx.contador_temp += 1;
                let temporario = destino.with_extension(format!(
                    "tmp-muse-{}-{}",
                    std::process::id(),
                    ctx.contador_temp
                ));
                // Temporário já no tamanho final: os pedaços gravam
                // cada um no seu trecho, sem brigar.
                match File::create(&temporario).and_then(|f| f.set_len(item.tamanho)) {
                    Ok(()) => trabalhos.push(TrabalhoIso {
                        item,
                        destino: Some(destino),
                        temporario: Some(temporario),
                        pedacos_restantes: AtomicUsize::new(0),
                        falhou: AtomicBool::new(false),
                    }),
                    Err(erro) => ctx
                        .resultado
                        .erros
                        .push(format!("criar {}: {erro}", temporario.display())),
                }
            }
            Ok(None) => ctx.resultado.pulados += 1,
            Err(erro) => ctx.resultado.erros.push(erro),
        }
    }

    // Tarefas: (índice do trabalho, início, tamanho do pedaço).
    const PEDACO: u64 = 16 * 1024 * 1024;
    let mut tarefas: Vec<(usize, u64, u64)> = Vec::new();
    for (indice, trabalho) in trabalhos.iter().enumerate() {
        let tamanho = trabalho.item.tamanho;
        let pedacos = if matches!(leitor, LeitorIso::Udf(_)) && tamanho > PEDACO {
            tamanho.div_ceil(PEDACO)
        } else {
            1
        };
        trabalho
            .pedacos_restantes
            .store(pedacos as usize, Ordering::Relaxed);
        for pedaco in 0..pedacos {
            let inicio = pedaco * PEDACO;
            tarefas.push((indice, inicio, (tamanho - inicio).min(PEDACO)));
        }
    }

    let feitos = AtomicU64::new(ctx.feitos);
    let extraidos = AtomicUsize::new(0);
    let bytes = AtomicU64::new(0);
    let erros: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let progresso = ctx.progresso;
    let total = ctx.total;
    let cancelar = ctx.cancelar;
    let teste = ctx.teste;
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads_extracao())
        .build()
        .map_err(|e| format!("criar threads de extração: {e}"))?;
    pool.install(|| {
        // O leitor UDF não é compartilhável: cada thread abre o seu
        // (a leitura posicional em si é paralela, sem trava).
        tarefas
            .par_iter()
            .map_init(
                || abrir_iso(caminho).ok(),
                |leitor_local, &(indice, inicio, tamanho)| {
                    let Some(leitor) = leitor_local.as_ref() else {
                        if let Ok(mut erros) = erros.lock() {
                            erros.push(format!("abrir {} de novo falhou", caminho.display()));
                        }
                        return;
                    };
            let trabalho = &trabalhos[indice];
            let nome = &trabalho.item.caminho;
            let resultado = (|| -> Result<u64, String> {
                if cancelar.load(Ordering::Relaxed) {
                    return Err("cancelado pelo usuário".to_string());
                }
                let mut buffer = vec![0u8; 4 * 1024 * 1024];
                let mut saida: Option<File> = match &trabalho.temporario {
                    Some(temporario) => {
                        let mut arquivo = std::fs::OpenOptions::new()
                            .write(true)
                            .open(temporario)
                            .map_err(|e| format!("abrir {}: {e}", temporario.display()))?;
                        arquivo
                            .seek(SeekFrom::Start(inicio))
                            .map_err(|e| format!("gravar {nome}: {e}"))?;
                        Some(arquivo)
                    }
                    None => None,
                };
                match &leitor {
                    LeitorIso::Udf(udf) => {
                        let mut restante = tamanho;
                        let mut posicao = inicio;
                        while restante > 0 {
                            crate::aguardar_se_pausado(cancelar);
                            if cancelar.load(Ordering::Relaxed) {
                                return Err("cancelado pelo usuário".to_string());
                            }
                            let ler = (buffer.len() as u64).min(restante) as usize;
                            let lidos = udf
                                .read_at(trabalho.item.indice, posicao, &mut buffer[..ler])
                                .map_err(|e| format!("ler {nome}: {e}"))?;
                            if lidos == 0 {
                                return Err(format!(
                                    "ler {nome}: ISO truncado no meio do arquivo"
                                ));
                            }
                            if let Some(saida) = &mut saida {
                                saida
                                    .write_all(&buffer[..lidos])
                                    .map_err(|e| format!("gravar {nome}: {e}"))?;
                            }
                            posicao += lidos as u64;
                            restante -= lidos as u64;
                            let agora =
                                feitos.fetch_add(lidos as u64, Ordering::Relaxed) + lidos as u64;
                            (progresso)(nome, posicao, trabalho.item.tamanho, agora, total);
                        }
                        Ok(tamanho)
                    }
                    LeitorIso::Iso9660(iso) => {
                        // ISO9660: arquivo inteiro por tarefa.
                        let arquivo = File::open(caminho)
                            .map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
                        let mut leitor_item = LeitorExtents {
                            arquivo,
                            extents: &iso.index().extents[trabalho.item.indice],
                            atual: 0,
                            posicao_no_extent: 0,
                        };
                        let mut total_lido = 0u64;
                        loop {
                            crate::aguardar_se_pausado(cancelar);
                            if cancelar.load(Ordering::Relaxed) {
                                return Err("cancelado pelo usuário".to_string());
                            }
                            let n = leitor_item
                                .read(&mut buffer)
                                .map_err(|e| format!("ler {nome}: {e}"))?;
                            if n == 0 {
                                break;
                            }
                            if let Some(saida) = &mut saida {
                                saida
                                    .write_all(&buffer[..n])
                                    .map_err(|e| format!("gravar {nome}: {e}"))?;
                            }
                            total_lido += n as u64;
                            let agora = feitos.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                            (progresso)(nome, total_lido, trabalho.item.tamanho, agora, total);
                        }
                        Ok(total_lido)
                    }
                }
            })();
            match resultado {
                Ok(lidos) => {
                    bytes.fetch_add(lidos, Ordering::Relaxed);
                }
                Err(erro) => {
                    trabalho.falhou.store(true, Ordering::Relaxed);
                    if !cancelar.load(Ordering::Relaxed) {
                        if let Ok(mut erros) = erros.lock() {
                            erros.push(erro);
                        }
                    }
                }
            }
            // Último pedaço do arquivo publica o resultado.
            if trabalho.pedacos_restantes.fetch_sub(1, Ordering::SeqCst) == 1 {
                if trabalho.falhou.load(Ordering::Relaxed) || cancelar.load(Ordering::Relaxed) {
                    if let Some(temporario) = &trabalho.temporario {
                        let _ = std::fs::remove_file(temporario);
                    }
                } else if teste {
                    extraidos.fetch_add(1, Ordering::Relaxed);
                } else if let (Some(temporario), Some(destino)) =
                    (&trabalho.temporario, &trabalho.destino)
                {
                    let publicar = (|| -> io::Result<()> {
                        if destino.exists() || destino.is_symlink() {
                            std::fs::remove_file(destino)?;
                        }
                        std::fs::rename(temporario, destino)
                    })();
                    match publicar {
                        Ok(()) => {
                            extraidos.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(erro) => {
                            let _ = std::fs::remove_file(temporario);
                            if let Ok(mut erros) = erros.lock() {
                                erros.push(format!("mover para {}: {erro}", destino.display()));
                            }
                        }
                    }
                }
            }
                },
            )
            .for_each(|()| ());
    });

    ctx.feitos = feitos.load(Ordering::Relaxed);
    ctx.resultado.extraidos += extraidos.load(Ordering::Relaxed);
    ctx.resultado.bytes += bytes.load(Ordering::Relaxed);
    if let Ok(erros) = erros.into_inner() {
        ctx.resultado.erros.extend(erros);
    }
    if ctx.cancelado() {
        ctx.resultado.cancelado = true;
        return Err("cancelado pelo usuário".to_string());
    }
    Ok(())
}
