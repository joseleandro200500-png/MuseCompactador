//! Criar arquivos compactados: ZIP, 7Z, RAR e TAR.GZ, com senha
//! (ZIP, 7Z e RAR), nível de compressão, comentário e divisão em
//! partes (.001 nos genéricos; volumes .part1.rar no RAR).

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use crate::arquivo::Progresso;
use crate::{civil_de_dias, fuso_local_segundos, log};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatoCriacao {
    Zip,
    SeteZ,
    Rar,
    TarGz,
}

impl FormatoCriacao {
    pub fn de_texto(texto: &str) -> FormatoCriacao {
        match texto {
            "7z" => FormatoCriacao::SeteZ,
            "rar" => FormatoCriacao::Rar,
            "tar.gz" => FormatoCriacao::TarGz,
            _ => FormatoCriacao::Zip,
        }
    }
    pub fn extensao(&self) -> &'static str {
        match self {
            FormatoCriacao::Zip => "zip",
            FormatoCriacao::SeteZ => "7z",
            FormatoCriacao::Rar => "rar",
            FormatoCriacao::TarGz => "tar.gz",
        }
    }
    pub fn nome(&self) -> &'static str {
        match self {
            FormatoCriacao::Zip => "ZIP",
            FormatoCriacao::SeteZ => "7Z",
            FormatoCriacao::Rar => "RAR",
            FormatoCriacao::TarGz => "TAR.GZ",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OpcoesCriacao {
    pub formato: FormatoCriacao,
    /// 0 = armazenar (sem compressão), 1 = rápido, 6 = normal, 9 = máximo.
    pub nivel: u32,
    pub senha: Option<String>,
    pub comentario: Option<String>,
    /// Dividir o resultado em partes deste tamanho (MB).
    pub dividir_mb: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ItemCriacao {
    pub origem: PathBuf,
    /// Caminho dentro do arquivo, com `/`.
    pub nome_interno: String,
    pub pasta: bool,
    pub tamanho: u64,
}

#[derive(Debug, Clone)]
pub struct ResultadoCriacao {
    pub caminho: PathBuf,
    pub tamanho: u64,
    pub arquivos: usize,
    pub bytes_originais: u64,
    /// Preenchido quando o resultado foi dividido em partes.
    pub partes: Vec<PathBuf>,
}

/// Expande arquivos e pastas (recursivo) na lista que entra no
/// arquivo. Nomes repetidos no topo ganham " (1)", " (2)"...
pub fn coletar(itens: &[PathBuf]) -> Result<Vec<ItemCriacao>, String> {
    let mut resultado = Vec::new();
    let mut nomes_topo: HashSet<String> = HashSet::new();
    for item in itens {
        let meta = std::fs::metadata(item)
            .map_err(|e| format!("não consegui acessar {}: {e}", item.display()))?;
        let nome_base = item
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "arquivo".to_string());
        let nome_topo = nome_livre(&nome_base, &mut nomes_topo);
        if meta.is_dir() {
            coletar_pasta(item, &nome_topo, &mut resultado);
        } else {
            resultado.push(ItemCriacao {
                origem: item.clone(),
                nome_interno: nome_topo,
                pasta: false,
                tamanho: meta.len(),
            });
        }
    }
    if resultado.is_empty() {
        return Err("nenhum arquivo para compactar".to_string());
    }
    Ok(resultado)
}

fn nome_livre(nome: &str, usados: &mut HashSet<String>) -> String {
    if usados.insert(nome.to_ascii_lowercase()) {
        return nome.to_string();
    }
    let (tronco, extensao) = match nome.rfind('.') {
        Some(pos) if pos > 0 => (&nome[..pos], &nome[pos..]),
        _ => (nome, ""),
    };
    for numero in 1..10_000 {
        let candidato = format!("{tronco} ({numero}){extensao}");
        if usados.insert(candidato.to_ascii_lowercase()) {
            return candidato;
        }
    }
    nome.to_string()
}

fn coletar_pasta(pasta: &Path, prefixo: &str, resultado: &mut Vec<ItemCriacao>) {
    resultado.push(ItemCriacao {
        origem: pasta.to_path_buf(),
        nome_interno: prefixo.to_string(),
        pasta: true,
        tamanho: 0,
    });
    let mut filhos: Vec<PathBuf> = match std::fs::read_dir(pasta) {
        Ok(leitura) => leitura.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(erro) => {
            log(&format!("criar: não li a pasta {}: {erro}", pasta.display()));
            return;
        }
    };
    filhos.sort();
    for filho in filhos {
        let nome = filho
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let interno = format!("{prefixo}/{nome}");
        match std::fs::symlink_metadata(&filho) {
            Ok(meta) if meta.file_type().is_symlink() => {
                log(&format!("criar: link ignorado: {}", filho.display()));
            }
            Ok(meta) if meta.is_dir() => coletar_pasta(&filho, &interno, resultado),
            Ok(meta) => resultado.push(ItemCriacao {
                origem: filho,
                nome_interno: interno,
                pasta: false,
                tamanho: meta.len(),
            }),
            Err(erro) => log(&format!("criar: ignorei {}: {erro}", filho.display())),
        }
    }
}

/// Resumo rápido para a tela de criação: quantos arquivos e bytes.
pub fn resumo_itens(itens: &[PathBuf]) -> (usize, u64) {
    match coletar(itens) {
        Ok(coletados) => (
            coletados.iter().filter(|i| !i.pasta).count(),
            coletados.iter().map(|i| i.tamanho).sum(),
        ),
        Err(_) => (0, 0),
    }
}

/// Leitor que reporta progresso e respeita o cancelamento.
struct LeitorProgresso<'a, R: Read> {
    interno: R,
    nome: String,
    item_feitos: u64,
    item_total: u64,
    feitos: &'a mut u64,
    total: u64,
    progresso: Progresso<'a>,
    cancelar: &'a AtomicBool,
}

impl<R: Read> Read for LeitorProgresso<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        crate::aguardar_se_pausado(self.cancelar);
        if self.cancelar.load(Ordering::Relaxed) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelado"));
        }
        let lidos = self.interno.read(buffer)?;
        *self.feitos += lidos as u64;
        self.item_feitos += lidos as u64;
        (self.progresso)(&self.nome, self.item_feitos, self.item_total, *self.feitos, self.total);
        Ok(lidos)
    }
}

pub fn criar(
    destino: &Path,
    itens: &[PathBuf],
    opcoes: &OpcoesCriacao,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<ResultadoCriacao, String> {
    if opcoes.senha.is_some() && opcoes.formato == FormatoCriacao::TarGz {
        return Err("TAR.GZ não tem senha; use ZIP, 7Z ou RAR para proteger com senha".to_string());
    }
    let mut coletados = coletar(itens)?;
    // Nunca incluir o próprio destino (nem o temporário) se ele
    // estiver dentro de uma pasta sendo compactada.
    let destino_abs = std::path::absolute(destino).unwrap_or_else(|_| destino.to_path_buf());
    coletados.retain(|item| {
        std::path::absolute(&item.origem)
            .map(|abs| abs != destino_abs)
            .unwrap_or(true)
    });
    let total: u64 = coletados.iter().map(|i| i.tamanho).sum();
    let arquivos = coletados.iter().filter(|i| !i.pasta).count();
    if let Some(pai) = destino.parent() {
        if !pai.as_os_str().is_empty() {
            std::fs::create_dir_all(pai)
                .map_err(|e| format!("criar pasta {}: {e}", pai.display()))?;
        }
    }
    // RAR dividido usa volumes nativos (.part1.rar, .part2.rar...),
    // que o WinRAR e o próprio Compactador abrem direto.
    if opcoes.formato == FormatoCriacao::Rar {
        if let Some(mb) = opcoes.dividir_mb.filter(|mb| *mb > 0) {
            let partes = criar_rar_volumes(destino, &coletados, opcoes, total, mb, progresso, cancelar)
                .map_err(|erro| {
                    if cancelar.load(Ordering::Relaxed) {
                        "cancelado pelo usuário".to_string()
                    } else {
                        erro
                    }
                })?;
            let tamanho: u64 = partes
                .iter()
                .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
                .sum();
            return Ok(ResultadoCriacao {
                caminho: partes.first().cloned().unwrap_or_else(|| destino.to_path_buf()),
                tamanho,
                arquivos,
                bytes_originais: total,
                partes: if partes.len() > 1 { partes } else { Vec::new() },
            });
        }
    }
    let temporario = destino.with_extension(format!("tmp-muse-{}", std::process::id()));
    let resultado = match opcoes.formato {
        FormatoCriacao::Zip => criar_zip(&temporario, &coletados, opcoes, total, progresso, cancelar),
        FormatoCriacao::SeteZ => {
            criar_7z(&temporario, &coletados, opcoes, total, progresso, cancelar)
        }
        FormatoCriacao::TarGz => {
            criar_tar_gz(&temporario, &coletados, opcoes, total, progresso, cancelar)
        }
        FormatoCriacao::Rar => {
            criar_rar(&temporario, &coletados, opcoes, total, progresso, cancelar)
        }
    };
    if let Err(erro) = resultado {
        let _ = std::fs::remove_file(&temporario);
        if cancelar.load(Ordering::Relaxed) {
            return Err("cancelado pelo usuário".to_string());
        }
        return Err(erro);
    }
    if destino.exists() {
        std::fs::remove_file(destino)
            .map_err(|e| format!("substituir {}: {e}", destino.display()))?;
    }
    std::fs::rename(&temporario, destino)
        .map_err(|e| format!("mover para {}: {e}", destino.display()))?;
    let tamanho = std::fs::metadata(destino).map(|m| m.len()).unwrap_or(0);
    let mut partes = Vec::new();
    if let Some(mb) = opcoes
        .dividir_mb
        .filter(|mb| *mb > 0 && opcoes.formato != FormatoCriacao::Rar)
    {
        partes = dividir(destino, mb * 1024 * 1024, progresso, cancelar)?;
        if partes.len() > 1 {
            std::fs::remove_file(destino)
                .map_err(|e| format!("remover original após dividir: {e}"))?;
        } else {
            partes.clear();
        }
    }
    Ok(ResultadoCriacao {
        caminho: destino.to_path_buf(),
        tamanho,
        arquivos,
        bytes_originais: total,
        partes,
    })
}

fn mtime_unix(caminho: &Path) -> Option<i64> {
    std::fs::metadata(caminho)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

fn criar_zip(
    destino: &Path,
    itens: &[ItemCriacao],
    opcoes: &OpcoesCriacao,
    total: u64,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<(), String> {
    let arquivo =
        File::create(destino).map_err(|e| format!("criar {}: {e}", destino.display()))?;
    let mut zip = zip::ZipWriter::new(arquivo);
    if let Some(comentario) = &opcoes.comentario {
        if !comentario.trim().is_empty() {
            zip.set_comment(comentario.clone())
                .map_err(|e| format!("gravar comentário: {e}"))?;
        }
    }
    let fuso = fuso_local_segundos();
    let mut feitos: u64 = 0;
    for item in itens {
        if cancelar.load(Ordering::Relaxed) {
            return Err("cancelado pelo usuário".to_string());
        }
        let mut opcoes_arquivo = zip::write::SimpleFileOptions::default()
            .compression_method(if opcoes.nivel == 0 {
                zip::CompressionMethod::Stored
            } else {
                zip::CompressionMethod::Deflated
            })
            // Stored não aceita nível; Deflate aceita 1..=9.
            .compression_level(if opcoes.nivel == 0 {
                None
            } else {
                Some(opcoes.nivel.min(9) as i64)
            })
            .large_file(item.tamanho >= 0xFFFF_FFFF);
        if let Some(unix) = mtime_unix(&item.origem) {
            let local = unix + fuso;
            let (ano, mes, dia) = civil_de_dias(local.div_euclid(86_400));
            let segundos = local.rem_euclid(86_400);
            if let Ok(data) = zip::DateTime::from_date_and_time(
                ano.clamp(1980, 2107) as u16,
                mes as u8,
                dia as u8,
                (segundos / 3600) as u8,
                ((segundos % 3600) / 60) as u8,
                (segundos % 60) as u8,
            ) {
                opcoes_arquivo = opcoes_arquivo.last_modified_time(data);
            }
        }
        if item.pasta {
            zip.add_directory(format!("{}/", item.nome_interno), opcoes_arquivo)
                .map_err(|e| format!("adicionar pasta {}: {e}", item.nome_interno))?;
            continue;
        }
        (progresso)(&item.nome_interno, 0, item.tamanho, feitos, total);
        let opcoes_arquivo = match &opcoes.senha {
            Some(senha) => opcoes_arquivo.with_aes_encryption(zip::AesMode::Aes256, senha),
            None => opcoes_arquivo,
        };
        zip.start_file(&item.nome_interno, opcoes_arquivo)
            .map_err(|e| format!("adicionar {}: {e}", item.nome_interno))?;
        let origem = File::open(&item.origem)
            .map_err(|e| format!("abrir {}: {e}", item.origem.display()))?;
        let mut leitor = LeitorProgresso {
            interno: origem,
            nome: item.nome_interno.clone(),
            item_feitos: 0,
            item_total: item.tamanho,
            feitos: &mut feitos,
            total,
            progresso,
            cancelar,
        };
        io::copy(&mut leitor, &mut zip)
            .map_err(|e| format!("compactar {}: {e}", item.nome_interno))?;
    }
    zip.finish()
        .map_err(|e| format!("fechar o ZIP: {e}"))?;
    Ok(())
}

fn criar_7z(
    destino: &Path,
    itens: &[ItemCriacao],
    opcoes: &OpcoesCriacao,
    total: u64,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<(), String> {
    let mut escritor = sevenz_rust::SevenZWriter::create(destino)
        .map_err(|e| format!("criar {}: {e}", destino.display()))?;
    let mut metodos: Vec<sevenz_rust::SevenZMethodConfiguration> = Vec::new();
    if let Some(senha) = &opcoes.senha {
        metodos.push(
            sevenz_rust::AesEncoderOptions::new(sevenz_rust::Password::from(senha.as_str()))
                .into(),
        );
        // Com senha, o cabeçalho também é criptografado: nem os
        // nomes dos arquivos aparecem sem a senha.
        escritor.set_encrypt_header(true);
    }
    // O escritor 7z em Rust só codifica LZMA2 (sem COPY): o nível 0
    // vira o preset mais rápido do LZMA2, não "armazenar" puro.
    metodos.push(sevenz_rust::lzma::LZMA2Options::with_preset(opcoes.nivel.min(9)).into());
    escritor.set_content_methods(metodos);
    let mut feitos: u64 = 0;
    for item in itens {
        if cancelar.load(Ordering::Relaxed) {
            return Err("cancelado pelo usuário".to_string());
        }
        let entrada =
            sevenz_rust::SevenZArchiveEntry::from_path(&item.origem, item.nome_interno.clone());
        if item.pasta {
            escritor
                .push_archive_entry::<io::Empty>(entrada, None)
                .map_err(|e| format!("adicionar pasta {}: {e}", item.nome_interno))?;
            continue;
        }
        (progresso)(&item.nome_interno, 0, item.tamanho, feitos, total);
        let origem = File::open(&item.origem)
            .map_err(|e| format!("abrir {}: {e}", item.origem.display()))?;
        let leitor = LeitorProgresso {
            interno: origem,
            nome: item.nome_interno.clone(),
            item_feitos: 0,
            item_total: item.tamanho,
            feitos: &mut feitos,
            total,
            progresso,
            cancelar,
        };
        escritor
            .push_archive_entry(entrada, Some(leitor))
            .map_err(|e| format!("compactar {}: {e}", item.nome_interno))?;
    }
    escritor
        .finish()
        .map_err(|e| format!("fechar o 7Z: {e}"))?;
    Ok(())
}

fn criar_tar_gz(
    destino: &Path,
    itens: &[ItemCriacao],
    opcoes: &OpcoesCriacao,
    total: u64,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<(), String> {
    let arquivo =
        File::create(destino).map_err(|e| format!("criar {}: {e}", destino.display()))?;
    let gzip = flate2::write::GzEncoder::new(
        arquivo,
        flate2::Compression::new(opcoes.nivel.min(9)),
    );
    let mut tar = tar::Builder::new(gzip);
    let mut feitos: u64 = 0;
    for item in itens {
        if cancelar.load(Ordering::Relaxed) {
            return Err("cancelado pelo usuário".to_string());
        }
        let mut cabecalho = tar::Header::new_gnu();
        cabecalho.set_mtime(mtime_unix(&item.origem).unwrap_or(0).max(0) as u64);
        if item.pasta {
            cabecalho.set_entry_type(tar::EntryType::Directory);
            cabecalho.set_size(0);
            cabecalho.set_mode(0o755);
            cabecalho.set_cksum();
            tar.append_data(&mut cabecalho, &item.nome_interno, io::empty())
                .map_err(|e| format!("adicionar pasta {}: {e}", item.nome_interno))?;
            continue;
        }
        (progresso)(&item.nome_interno, 0, item.tamanho, feitos, total);
        cabecalho.set_entry_type(tar::EntryType::Regular);
        cabecalho.set_size(item.tamanho);
        cabecalho.set_mode(0o644);
        cabecalho.set_cksum();
        let origem = File::open(&item.origem)
            .map_err(|e| format!("abrir {}: {e}", item.origem.display()))?;
        let mut leitor = LeitorProgresso {
            interno: origem,
            nome: item.nome_interno.clone(),
            item_feitos: 0,
            item_total: item.tamanho,
            feitos: &mut feitos,
            total,
            progresso,
            cancelar,
        };
        tar.append_data(&mut cabecalho, &item.nome_interno, &mut leitor)
            .map_err(|e| format!("compactar {}: {e}", item.nome_interno))?;
    }
    let gzip = tar
        .into_inner()
        .map_err(|e| format!("fechar o TAR: {e}"))?;
    gzip.finish().map_err(|e| format!("fechar o GZ: {e}"))?;
    Ok(())
}

// ---------------------------------------------------------------------
// Dividir e juntar partes (.001, .002, ...)
// ---------------------------------------------------------------------

pub fn dividir(
    caminho: &Path,
    tamanho_parte: u64,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<Vec<PathBuf>, String> {
    if tamanho_parte == 0 {
        return Err("tamanho da parte inválido".to_string());
    }
    let total = std::fs::metadata(caminho)
        .map(|m| m.len())
        .map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    if total <= tamanho_parte {
        return Ok(vec![caminho.to_path_buf()]);
    }
    let mut origem =
        File::open(caminho).map_err(|e| format!("abrir {}: {e}", caminho.display()))?;
    let mut partes = Vec::new();
    let mut feitos: u64 = 0;
    let mut numero = 1u32;
    loop {
        if cancelar.load(Ordering::Relaxed) {
            for parte in &partes {
                let _ = std::fs::remove_file(parte);
            }
            return Err("cancelado pelo usuário".to_string());
        }
        let parte = PathBuf::from(format!("{}.{numero:03}", caminho.display()));
        let mut saida =
            File::create(&parte).map_err(|e| format!("criar {}: {e}", parte.display()))?;
        let mut restante = tamanho_parte;
        let mut buffer = vec![0u8; 256 * 1024];
        while restante > 0 {
            let ler = (buffer.len() as u64).min(restante) as usize;
            let lidos = origem
                .read(&mut buffer[..ler])
                .map_err(|e| format!("ler {}: {e}", caminho.display()))?;
            if lidos == 0 {
                break;
            }
            saida
                .write_all(&buffer[..lidos])
                .map_err(|e| format!("gravar {}: {e}", parte.display()))?;
            restante -= lidos as u64;
            feitos += lidos as u64;
            (progresso)(&parte.display().to_string(), 0, 0, feitos, total);
        }
        saida.flush().map_err(|e| e.to_string())?;
        partes.push(parte);
        numero += 1;
        if feitos >= total {
            break;
        }
    }
    Ok(partes)
}

/// Remonta um arquivo dividido a partir da primeira parte (.001).
/// Devolve o caminho do arquivo remontado (sem o .001).
pub fn juntar(
    primeira_parte: &Path,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<PathBuf, String> {
    let nome = primeira_parte
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tronco = nome
        .strip_suffix(".001")
        .ok_or_else(|| "escolha a primeira parte, a que termina em .001".to_string())?;
    let destino = primeira_parte.with_file_name(tronco);
    let mut partes = Vec::new();
    let mut numero = 1u32;
    loop {
        let parte = PathBuf::from(format!(
            "{}.{numero:03}",
            destino.display()
        ));
        if parte.exists() {
            partes.push(parte);
            numero += 1;
        } else {
            break;
        }
    }
    if partes.len() < 2 {
        return Err(format!(
            "não encontrei a parte .002 ao lado de {}",
            primeira_parte.display()
        ));
    }
    let total: u64 = partes
        .iter()
        .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
        .sum();
    let temporario = destino.with_extension(format!("tmp-muse-{}", std::process::id()));
    let resultado = (|| -> Result<(), String> {
        let mut saida =
            File::create(&temporario).map_err(|e| format!("criar {}: {e}", temporario.display()))?;
        let mut feitos: u64 = 0;
        for parte in &partes {
            if cancelar.load(Ordering::Relaxed) {
                return Err("cancelado pelo usuário".to_string());
            }
            let mut origem =
                File::open(parte).map_err(|e| format!("abrir {}: {e}", parte.display()))?;
            let mut leitor = LeitorProgresso {
                interno: &mut origem,
                nome: parte.display().to_string(),
                item_feitos: 0,
                item_total: 0,
                feitos: &mut feitos,
                total,
                progresso,
                cancelar,
            };
            io::copy(&mut leitor, &mut saida)
                .map_err(|e| format!("juntar {}: {e}", parte.display()))?;
        }
        saida.flush().map_err(|e| e.to_string())?;
        Ok(())
    })();
    if let Err(erro) = resultado {
        let _ = std::fs::remove_file(&temporario);
        return Err(erro);
    }
    if destino.exists() {
        std::fs::remove_file(&destino)
            .map_err(|e| format!("substituir {}: {e}", destino.display()))?;
    }
    std::fs::rename(&temporario, &destino)
        .map_err(|e| format!("mover para {}: {e}", destino.display()))?;
    Ok(destino)
}

// ---------------------------------------------------------------------
// Criar RAR (rars, Rust puro): RAR 5, senha com nomes criptografados,
// comentário e volumes nativos.
// ---------------------------------------------------------------------

struct ProgressoRar<'a> {
    progresso: Progresso<'a>,
    cancelar: &'a AtomicBool,
    total: u64,
    atual: std::sync::Mutex<String>,
}

impl rars::WriteProgress for ProgressoRar<'_> {
    fn report(&self, evento: rars::WriteProgressEvent<'_>) {
        match evento {
            rars::WriteProgressEvent::EntryStarted { name, .. } => {
                let nome = String::from_utf8_lossy(name).into_owned();
                if let Ok(mut atual) = self.atual.lock() {
                    *atual = nome.clone();
                }
                (self.progresso)(&nome, 0, 0, 0, self.total);
            }
            rars::WriteProgressEvent::Advanced {
                operation: rars::WriteOperation::Compression,
                completed_bytes,
                ..
            } => {
                let nome = self
                    .atual
                    .lock()
                    .map(|atual| atual.clone())
                    .unwrap_or_default();
                (self.progresso)(&nome, 0, 0, completed_bytes.min(self.total), self.total);
            }
            _ => {}
        }
    }

    fn is_cancelled(&self) -> bool {
        self.cancelar.load(Ordering::Relaxed)
    }
}

fn montar_builder_rar(
    itens: &[ItemCriacao],
    opcoes: &OpcoesCriacao,
) -> Result<rars::Builder, String> {
    // Níveis do app (0,1,6,9) para os do RAR (armazenar, 1..=5).
    let nivel_rar = match opcoes.nivel {
        0 => None,
        1..=2 => Some(1),
        3..=4 => Some(2),
        5..=6 => Some(3),
        7..=8 => Some(4),
        _ => Some(5),
    };
    let mut builder = rars::Builder::new(rars::ArchiveVersion::Rar50)
        .store(opcoes.nivel == 0)
        .compression_level(nivel_rar)
        .password(opcoes.senha.as_ref().map(|s| s.as_bytes().to_vec()))
        // Com senha, nem os nomes dos arquivos aparecem sem ela.
        .header_encryption(opcoes.senha.is_some())
        .comment(
            opcoes
                .comentario
                .as_ref()
                .filter(|c| !c.trim().is_empty())
                .map(|c| c.as_bytes().to_vec()),
        );
    for item in itens {
        if item.pasta {
            let mtime = mtime_unix(&item.origem).and_then(|unix| rars::Timestamp::new(unix, 0));
            builder
                .add_directory(item.nome_interno.as_bytes().to_vec(), mtime, None)
                .map_err(|e| format!("adicionar pasta {}: {e}", item.nome_interno))?;
        } else {
            builder
                .add_path(&item.origem, item.nome_interno.as_bytes())
                .map_err(|e| format!("adicionar {}: {e}", item.nome_interno))?;
        }
    }
    Ok(builder)
}

fn criar_rar(
    destino: &Path,
    itens: &[ItemCriacao],
    opcoes: &OpcoesCriacao,
    total: u64,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<(), String> {
    let builder = montar_builder_rar(itens, opcoes)?;
    let progresso_rar = ProgressoRar {
        progresso,
        cancelar,
        total,
        atual: std::sync::Mutex::new(String::new()),
    };
    builder
        .write_to_path(destino, Some(&progresso_rar))
        .map_err(|e| format!("criar o RAR: {e}"))?;
    (progresso)("", 0, 0, total, total);
    Ok(())
}

fn criar_rar_volumes(
    destino: &Path,
    itens: &[ItemCriacao],
    opcoes: &OpcoesCriacao,
    total: u64,
    dividir_mb: u64,
    progresso: Progresso,
    cancelar: &AtomicBool,
) -> Result<Vec<PathBuf>, String> {
    let builder = montar_builder_rar(itens, opcoes)?
        .volume_size(Some((dividir_mb * 1024 * 1024) as usize));
    let progresso_rar = ProgressoRar {
        progresso,
        cancelar,
        total,
        atual: std::sync::Mutex::new(String::new()),
    };
    // nome.rar -> nome.part1.rar (o rars nomeia os seguintes).
    let nome = destino
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "arquivo.rar".to_string());
    let tronco = nome.strip_suffix(".rar").unwrap_or(&nome);
    let primeiro = destino.with_file_name(format!("{tronco}.part1.rar"));
    let partes = builder
        .write_volumes_to_path(
            &primeiro,
            true,
            &rars::WriterResources::default(),
            Some(&progresso_rar),
        )
        .map_err(|e| format!("criar os volumes RAR: {e}"))?;
    (progresso)("", 0, 0, total, total);
    Ok(partes)
}
