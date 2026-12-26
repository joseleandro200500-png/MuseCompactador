//! Muse Compactador 0.2.2 "Edição Leandro" — compactador de arquivos
//! estilo WinRAR, 100% original em Rust, num único .exe.
//!
//! Recriação inspirada nas funções do WinRAR; nenhum código da
//! RARLAB e não é fork do WinRAR. Abre/extrai ZIP, 7Z, RAR (1.3 ao
//! 7, com senha), ISO, TAR, TAR.GZ, TAR.XZ, GZ e XZ; cria ZIP, 7Z,
//! RAR e TAR.GZ, com senha no ZIP, 7Z e RAR.
//!
//! A página dentro da janela só desenha e manda comandos em JSON;
//! quem compacta e extrai é o Rust (crates/core), que devolve o
//! estado por window.__estado(json).
//!
//! Linha de comando (usada pelo menu de contexto do Windows):
//!   MuseCompactador.exe [arquivo]              abre o arquivo
//!   MuseCompactador.exe --compactar <itens...> tela de criação
//!   MuseCompactador.exe --extrair-aqui <arq>   extrai p/ pasta do nome
//!   MuseCompactador.exe --extrair-nesta-pasta <arq>
//!   MuseCompactador.exe --testar <arq>

#![cfg_attr(windows, windows_subsystem = "windows")]

mod atualizacao;
mod ui;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use muse_compactador_core::arquivo::{self, Formato, InfoArquivo, Politica};
use muse_compactador_core::criar::{self, FormatoCriacao, OpcoesCriacao};
use muse_compactador_core::{self as core, registro};
use serde::Serialize;
use tao::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::WindowBuilder,
};
use wry::{DragDropEvent, Rect, WebContext, WebView, WebViewBuilder};

const VERSAO: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug)]
enum Evento {
    Pagina(String),
    Progresso(String, String, u64, u64, u64, u64),
    Concluido(Result<PosOperacao, String>),
    Arrastou(Vec<PathBuf>),
    StatusAtualizacao(String),
    AvisoAtualizacao(String),
    AtualizacaoPronta { versao: String, caminho: PathBuf },
}

/// O que fazer quando uma operação em thread termina bem.
#[derive(Debug, Default)]
struct PosOperacao {
    aviso: Option<String>,
    info: Option<(InfoArquivo, Option<String>)>,
    pasta_destino: Option<PathBuf>,
    limpar_criacao: bool,
}

/// Operação esperando a senha do usuário.
#[derive(Debug, Clone)]
enum Pendente {
    Abrir(PathBuf),
    Extrair {
        destino: PathBuf,
        selecionados: Option<Vec<String>>,
        politica: Politica,
    },
    Testar,
    AbrirItem(String),
}

// ---------------------------------------------------------------------
// Estado enviado para a página
// ---------------------------------------------------------------------

#[derive(Serialize)]
struct EntradaEstado {
    caminho: String,
    nome: String,
    pasta: bool,
    tamanho: u64,
    tamanho_texto: String,
    compactado_texto: String,
    razao: String,
    modificado: Option<i64>,
    modificado_texto: String,
    tipo: String,
    metodo: String,
    criptografado: bool,
    link: bool,
}

#[derive(Serialize)]
struct ArquivoEstado {
    caminho: String,
    nome: String,
    formato: String,
    tamanho_texto: String,
    total_arquivos: usize,
    total_pastas: usize,
    tamanho_total_texto: String,
    razao: String,
    comentario: Option<String>,
    solido: bool,
    volumes: usize,
    tem_senha: bool,
}

#[derive(Serialize)]
struct ItemCriacaoEstado {
    caminho: String,
    nome: String,
    pasta: bool,
    tamanho_texto: String,
}

#[derive(Serialize)]
struct RecenteEstado {
    caminho: String,
    nome: String,
}

#[derive(Serialize)]
struct DadosEstado {
    formato: String,
    nivel: u32,
    politica: String,
}

#[derive(Serialize)]
struct ResumoCriacao {
    arquivos: usize,
    tamanho_texto: String,
}

#[derive(Serialize)]
struct Estado {
    versao: String,
    modo: String,
    arquivo: Option<ArquivoEstado>,
    entradas: Vec<EntradaEstado>,
    itens_criacao: Vec<ItemCriacaoEstado>,
    resumo_criacao: ResumoCriacao,
    recentes: Vec<RecenteEstado>,
    ocupado: bool,
    aviso: Option<String>,
    erro: Option<String>,
    pasta_destino: Option<String>,
    pedir_senha: bool,
    senha_errada: bool,
    dados: DadosEstado,
    associacao_ativa: bool,
    status_atualizacao: String,
    atualizacao_pronta: Option<String>,
}

fn razao_texto(original: u64, compactado: u64) -> String {
    if original == 0 {
        return "—".to_string();
    }
    let pct = compactado as f64 * 100.0 / original as f64;
    format!("{}%", format!("{pct:.0}"))
}

// ---------------------------------------------------------------------
// Aplicativo
// ---------------------------------------------------------------------

struct App {
    janela: tao::window::Window,
    _contexto: WebContext,
    pagina: WebView,
    proxy: EventLoopProxy<Evento>,
    dados: core::Dados,
    modo: String,
    info: Option<InfoArquivo>,
    senha: Option<String>,
    itens_criacao: Vec<PathBuf>,
    ocupado: bool,
    titulo_operacao: String,
    cancelar: Arc<AtomicBool>,
    pendente: Option<Pendente>,
    pedir_senha: bool,
    senha_errada: bool,
    aviso: Option<String>,
    erro: Option<String>,
    pasta_destino: Option<PathBuf>,
    fuso: i64,
    status_atualizacao: String,
    atualizacao_pronta: Option<(String, PathBuf)>,
}

impl App {
    fn salvar(&self) {
        if let Err(erro) = self.dados.salvar_em(&core::caminho_dados()) {
            core::log(&format!("falha ao salvar dados: {erro}"));
        }
    }

    fn estado(&self) -> Estado {
        let arquivo = self.info.as_ref().map(|info| ArquivoEstado {
            caminho: info.caminho.display().to_string(),
            nome: info
                .caminho
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            formato: info.formato.nome().to_string(),
            tamanho_texto: core::formatar_tamanho(info.tamanho_arquivo),
            total_arquivos: info.total_arquivos(),
            total_pastas: info.total_pastas(),
            tamanho_total_texto: core::formatar_tamanho(info.tamanho_total()),
            razao: razao_texto(info.tamanho_total(), info.tamanho_arquivo),
            comentario: info.comentario.clone(),
            solido: info.solido,
            volumes: info.volumes,
            tem_senha: info.tem_senha(),
        });
        let entradas = self
            .info
            .as_ref()
            .map(|info| {
                info.entradas
                    .iter()
                    .map(|e| EntradaEstado {
                        caminho: e.caminho.clone(),
                        nome: e.nome().to_string(),
                        pasta: e.pasta,
                        tamanho: e.tamanho,
                        tamanho_texto: if e.pasta {
                            String::new()
                        } else {
                            core::formatar_tamanho(e.tamanho)
                        },
                        compactado_texto: e
                            .compactado
                            .filter(|_| !e.pasta)
                            .map(core::formatar_tamanho)
                            .unwrap_or_default(),
                        razao: e
                            .compactado
                            .filter(|_| !e.pasta && e.tamanho > 0)
                            .map(|c| razao_texto(e.tamanho, c))
                            .unwrap_or_default(),
                        modificado: e.modificado,
                        modificado_texto: e
                            .modificado
                            .map(|unix| core::formatar_data(unix, self.fuso))
                            .unwrap_or_default(),
                        tipo: core::rotulo_tipo(e.nome(), e.pasta),
                        metodo: e.metodo.clone(),
                        criptografado: e.criptografado,
                        link: e.link,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let itens_criacao = self
            .itens_criacao
            .iter()
            .map(|caminho| {
                let (arquivos, bytes) = criar::resumo_itens(std::slice::from_ref(caminho));
                let _ = arquivos;
                ItemCriacaoEstado {
                    caminho: caminho.display().to_string(),
                    nome: caminho
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| caminho.display().to_string()),
                    pasta: caminho.is_dir(),
                    tamanho_texto: core::formatar_tamanho(bytes),
                }
            })
            .collect();
        let (arquivos_criacao, bytes_criacao) = criar::resumo_itens(&self.itens_criacao);
        Estado {
            versao: VERSAO.to_string(),
            modo: self.modo.clone(),
            arquivo,
            entradas,
            itens_criacao,
            resumo_criacao: ResumoCriacao {
                arquivos: arquivos_criacao,
                tamanho_texto: core::formatar_tamanho(bytes_criacao),
            },
            recentes: self
                .dados
                .recentes
                .iter()
                .map(|caminho| RecenteEstado {
                    nome: Path::new(caminho)
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| caminho.clone()),
                    caminho: caminho.clone(),
                })
                .collect(),
            ocupado: self.ocupado,
            aviso: self.aviso.clone(),
            erro: self.erro.clone(),
            pasta_destino: self
                .pasta_destino
                .as_ref()
                .map(|p| p.display().to_string()),
            pedir_senha: self.pedir_senha,
            senha_errada: self.senha_errada,
            dados: DadosEstado {
                formato: self.dados.formato_criacao.clone(),
                nivel: self.dados.nivel,
                politica: self.dados.politica.clone(),
            },
            associacao_ativa: registro::associacao_ativa(),
            status_atualizacao: self.status_atualizacao.clone(),
            atualizacao_pronta: self
                .atualizacao_pronta
                .as_ref()
                .map(|(versao, _)| versao.clone()),
        }
    }

    fn atualizar_pagina(&mut self) {
        if let Ok(json) = serde_json::to_string(&self.estado()) {
            let _ = self
                .pagina
                .evaluate_script(&format!("window.__estado && window.__estado({json})"));
        }
        // Aviso/erro são mostrados uma vez só.
        self.aviso = None;
        self.erro = None;
        self.pasta_destino = None;
    }

    fn ajustar_tamanho(&self) {
        let tamanho = self.janela.inner_size();
        let _ = self.pagina.set_bounds(Rect {
            position: PhysicalPosition::new(0, 0).into(),
            size: PhysicalSize::new(tamanho.width, tamanho.height).into(),
        });
    }

    fn mostrar_progresso(
        &self,
        item: &str,
        item_feitos: u64,
        item_total: u64,
        feitos: u64,
        total: u64,
    ) {
        let json = serde_json::json!({
            "ativo": true,
            "titulo": self.titulo_operacao,
            "item": item,
            "item_feitos": item_feitos,
            "item_total": item_total,
            "feitos": feitos,
            "total": total,
            "pausado": core::pausado(),
        });
        let _ = self
            .pagina
            .evaluate_script(&format!("window.__progresso && window.__progresso({json})"));
    }

    fn esconder_progresso(&self) {
        let _ = self
            .pagina
            .evaluate_script("window.__progresso && window.__progresso({ativo:false})");
    }

    /// Roda uma operação em thread: a janela nunca trava nem fecha
    /// por causa dela. Progresso é limitado a ~10x por segundo.
    fn operar<F>(&mut self, titulo: &str, trabalho: F)
    where
        F: FnOnce(&(dyn Fn(&str, u64, u64, u64, u64) + Sync), &AtomicBool) -> Result<PosOperacao, String>
            + Send
            + 'static,
    {
        if self.ocupado {
            self.erro = Some("Já tem uma operação em andamento. Aguarde ou cancele.".to_string());
            self.atualizar_pagina();
            return;
        }
        self.ocupado = true;
        self.titulo_operacao = titulo.to_string();
        self.cancelar.store(false, Ordering::Relaxed);
        core::definir_pausa(false);
        core::log(&format!("operacao iniciada: {titulo}"));
        self.mostrar_progresso("", 0, 0, 0, 0);
        self.atualizar_pagina();
        let proxy = self.proxy.clone();
        let cancelar = self.cancelar.clone();
        let titulo = titulo.to_string();
        std::thread::spawn(move || {
            let ultimo = Mutex::new(Instant::now() - Duration::from_millis(200));
            let proxy_progresso = proxy.clone();
            let titulo_progresso = titulo.clone();
            let progresso = move |item: &str, item_feitos: u64, item_total: u64, feitos: u64, total: u64| {
                if let Ok(mut ultimo) = ultimo.lock() {
                    if ultimo.elapsed() < Duration::from_millis(100) && feitos < total {
                        return;
                    }
                    *ultimo = Instant::now();
                }
                let _ = proxy_progresso.send_event(Evento::Progresso(
                    titulo_progresso.clone(),
                    item.to_string(),
                    item_feitos,
                    item_total,
                    feitos,
                    total,
                ));
            };
            let resultado =
                core::executar_protegido("operacao", || trabalho(&progresso, &cancelar))
                    .unwrap_or_else(|e| Err(e));
            match &resultado {
                Ok(pos) => core::log(&format!(
                    "operacao concluida: {titulo} -> {}",
                    pos.aviso.as_deref().unwrap_or("(sem aviso)")
                )),
                Err(erro) => core::log(&format!("operacao FALHOU: {titulo} -> {erro}")),
            }
            let _ = proxy.send_event(Evento::Concluido(resultado));
        });
    }

    fn concluir(&mut self, resultado: Result<PosOperacao, String>) {
        self.ocupado = false;
        core::definir_pausa(false);
        self.janela.set_minimized(false);
        self.esconder_progresso();
        match resultado {
            Ok(pos) => {
                self.pendente = None;
                self.pedir_senha = false;
                self.senha_errada = false;
                if pos.limpar_criacao {
                    self.itens_criacao.clear();
                }
                if let Some((info, senha)) = pos.info {
                    self.dados
                        .registrar_recente(&info.caminho.display().to_string());
                    self.salvar();
                    self.janela.set_title(&format!(
                        "{} — Muse Compactador {VERSAO}",
                        info.caminho
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default()
                    ));
                    self.info = Some(info);
                    self.senha = senha;
                    self.modo = "arquivo".to_string();
                }
                self.aviso = pos.aviso;
                self.pasta_destino = pos.pasta_destino;
            }
            Err(erro) if erro == arquivo::ERRO_SENHA_NECESSARIA => {
                self.pedir_senha = true;
                self.senha_errada = false;
            }
            Err(erro) if erro == arquivo::ERRO_SENHA_ERRADA => {
                self.pedir_senha = true;
                self.senha_errada = true;
            }
            Err(erro) => {
                self.pendente = None;
                self.erro = Some(erro);
            }
        }
        self.atualizar_pagina();
    }

    // -----------------------------------------------------------------
    // Ações
    // -----------------------------------------------------------------

    fn abrir_arquivo(&mut self, caminho: PathBuf, senha: Option<String>) {
        self.pendente = Some(Pendente::Abrir(caminho.clone()));
        self.operar("Abrindo arquivo…", move |_, _| {
            let info = arquivo::listar(&caminho, senha.as_deref())?;
            Ok(PosOperacao {
                info: Some((info, senha)),
                ..Default::default()
            })
        });
    }

    fn extrair(
        &mut self,
        destino: PathBuf,
        selecionados: Option<Vec<String>>,
        politica: Politica,
        senha: Option<String>,
    ) {
        let Some(info) = &self.info else {
            self.erro = Some("Nenhum arquivo aberto para extrair.".to_string());
            self.atualizar_pagina();
            return;
        };
        let caminho = info.caminho.clone();
        self.pendente = Some(Pendente::Extrair {
            destino: destino.clone(),
            selecionados: selecionados.clone(),
            politica,
        });
        self.dados.ultima_pasta_extracao = destino.display().to_string();
        self.salvar();
        let nome_arquivo = caminho
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.operar(
            &format!("Extraindo de {nome_arquivo}"),
            move |progresso, cancelar| {
            let resultado = arquivo::extrair(
                &caminho,
                senha.as_deref(),
                &destino,
                selecionados,
                politica,
                progresso,
                cancelar,
            )?;
            Ok(PosOperacao {
                aviso: Some(resumo_extracao(&resultado)),
                pasta_destino: Some(resultado.destino.clone()),
                ..Default::default()
            })
            },
        );
    }

    fn testar(&mut self, senha: Option<String>) {
        let Some(info) = &self.info else { return };
        let caminho = info.caminho.clone();
        let nome = caminho
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.pendente = Some(Pendente::Testar);
        self.operar(&format!("Testando {nome}"), move |progresso, cancelar| {
            let resultado = arquivo::testar(&caminho, senha.as_deref(), progresso, cancelar)?;
            let aviso = if resultado.cancelado {
                "Teste cancelado.".to_string()
            } else if resultado.erros.is_empty() {
                format!(
                    "Teste concluído: {nome} está íntegro ({} arquivo(s) conferidos).",
                    resultado.ok
                )
            } else {
                format!(
                    "Teste encontrou problema(s) em {nome}:\n{}",
                    resultado.erros.join("\n")
                )
            };
            Ok(PosOperacao {
                aviso: Some(aviso),
                ..Default::default()
            })
        });
    }

    fn abrir_item(&mut self, item: String, senha: Option<String>) {
        let Some(info) = &self.info else { return };
        let caminho = info.caminho.clone();
        self.pendente = Some(Pendente::AbrirItem(item.clone()));
        self.operar("Abrindo item…", move |_, cancelar| {
            let pasta_temp = core::pasta_dados()
                .join("temporarios")
                .join(format!("{}", std::process::id()));
            std::fs::create_dir_all(&pasta_temp)
                .map_err(|e| format!("criar pasta temporária: {e}"))?;
            let destino = pasta_temp.join(
                Path::new(&item)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "arquivo".to_string()),
            );
            let extraido =
                arquivo::extrair_um(&caminho, senha.as_deref(), &item, &destino, cancelar)?;
            abrir_com_padrao(&extraido)?;
            Ok(PosOperacao {
                aviso: Some(format!(
                    "Abri {} com o programa padrão do Windows (cópia temporária).",
                    extraido
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                )),
                ..Default::default()
            })
        });
    }

    fn retomar_pendente(&mut self, senha: String) {
        let Some(pendente) = self.pendente.clone() else {
            self.pedir_senha = false;
            self.atualizar_pagina();
            return;
        };
        self.pedir_senha = false;
        match pendente {
            Pendente::Abrir(caminho) => self.abrir_arquivo(caminho, Some(senha)),
            Pendente::Extrair {
                destino,
                selecionados,
                politica,
            } => self.extrair(destino, selecionados, politica, Some(senha)),
            Pendente::Testar => self.testar(Some(senha)),
            Pendente::AbrirItem(item) => self.abrir_item(item, Some(senha)),
        }
    }

    fn adicionar_itens(&mut self, novos: Vec<PathBuf>) {
        let existentes: HashSet<PathBuf> = self.itens_criacao.iter().cloned().collect();
        for item in novos {
            if !existentes.contains(&item) {
                self.itens_criacao.push(item);
            }
        }
        self.modo = "criar".to_string();
        self.atualizar_pagina();
    }

    fn tratar_arrastou(&mut self, caminhos: Vec<PathBuf>) {
        if caminhos.is_empty() || self.ocupado {
            return;
        }
        core::log(&format!("arrastou {} item(ns)", caminhos.len()));
        if caminhos.len() == 1 {
            let caminho = &caminhos[0];
            if caminho.is_file() {
                match Formato::detectar(caminho) {
                    Some(Formato::Parte) => {
                        let caminho = caminho.clone();
                        self.operar("Juntando partes…", move |progresso, cancelar| {
                            let remontado = criar::juntar(&caminho, progresso, cancelar)?;
                            let info = arquivo::listar(&remontado, None).ok();
                            Ok(PosOperacao {
                                aviso: Some(format!(
                                    "Partes remontadas em {}.",
                                    remontado.display()
                                )),
                                info: info.map(|i| (i, None)),
                                pasta_destino: remontado.parent().map(|p| p.to_path_buf()),
                                ..Default::default()
                            })
                        });
                        return;
                    }
                    Some(_) => {
                        self.abrir_arquivo(caminho.clone(), None);
                        return;
                    }
                    None => {}
                }
            }
        }
        self.adicionar_itens(caminhos);
    }

    fn tratar_comando(&mut self, mensagem: &str) {
        let comando: serde_json::Value = match serde_json::from_str(mensagem) {
            Ok(valor) => valor,
            Err(erro) => {
                core::log(&format!("comando invalido da pagina: {erro}"));
                return;
            }
        };
        let cmd = comando["cmd"].as_str().unwrap_or("");
        let texto = |chave: &str| comando[chave].as_str().unwrap_or("").to_string();
        match cmd {
            "abrir_dialogo" => {
                let dialogo = rfd::FileDialog::new()
                    .set_title("Abrir arquivo compactado")
                    .add_filter(
                        "Arquivos compactados",
                        &["zip", "7z", "rar", "tar", "gz", "tgz", "xz", "jar", "apk"],
                    )
                    .add_filter("Todos os arquivos", &["*"]);
                if let Some(caminho) = dialogo.pick_file() {
                    self.abrir_arquivo(caminho, None);
                }
            }
            "abrir" => {
                let caminho = PathBuf::from(texto("caminho"));
                if caminho.exists() {
                    self.abrir_arquivo(caminho, None);
                } else {
                    self.erro = Some(format!(
                        "Não encontrei {} (foi movido ou apagado?).",
                        caminho.display()
                    ));
                    self.dados
                        .recentes
                        .retain(|c| c != &caminho.display().to_string());
                    self.salvar();
                    self.atualizar_pagina();
                }
            }
            "fechar_arquivo" => {
                self.info = None;
                self.senha = None;
                self.modo = if self.itens_criacao.is_empty() {
                    "inicio".to_string()
                } else {
                    "criar".to_string()
                };
                self.janela
                    .set_title(&format!("Muse Compactador {VERSAO} — Edição Leandro"));
                self.atualizar_pagina();
            }
            "novo" => {
                self.modo = "criar".to_string();
                self.atualizar_pagina();
            }
            "adicionar_dialogo" => {
                if comando["pasta"].as_bool().unwrap_or(false) {
                    let dialogo = rfd::FileDialog::new().set_title("Escolher a pasta");
                    if let Some(pasta) = dialogo.pick_folder() {
                        self.adicionar_itens(vec![pasta]);
                    }
                } else {
                    let dialogo = rfd::FileDialog::new().set_title("Escolher arquivos");
                    if let Some(arquivos) = dialogo.pick_files() {
                        self.adicionar_itens(arquivos);
                    }
                }
            }
            "remover_item" => {
                let caminho = texto("caminho");
                self.itens_criacao
                    .retain(|i| i.display().to_string() != caminho);
                self.atualizar_pagina();
            }
            "limpar_criacao" => {
                self.itens_criacao.clear();
                self.modo = if self.info.is_some() {
                    "arquivo".to_string()
                } else {
                    "inicio".to_string()
                };
                self.atualizar_pagina();
            }
            "criar" => self.comando_criar(&comando),
            "extrair" => self.comando_extrair(&comando),
            "testar" => {
                let senha = self.senha.clone();
                self.testar(senha);
            }
            "abrir_item" => {
                let item = texto("item");
                let senha = self.senha.clone();
                self.abrir_item(item, senha);
            }
            "senha" => {
                let senha = texto("senha");
                self.retomar_pendente(senha);
            }
            "senha_cancelar" => {
                self.pedir_senha = false;
                self.pendente = None;
                self.atualizar_pagina();
            }
            "cancelar" => {
                core::definir_pausa(false);
                self.cancelar.store(true, Ordering::Relaxed);
                core::log("cancelamento pedido pelo usuario");
            }
            "pausar" => {
                let novo = !core::pausado();
                core::definir_pausa(novo);
                core::log(if novo {
                    "operacao pausada pelo usuario"
                } else {
                    "operacao retomada pelo usuario"
                });
                self.mostrar_progresso("", 0, 0, 0, 0);
            }
            "segundo_plano" => {
                // Igual ao WinRAR: a janela minimiza e a operação
                // continua; ao terminar, a janela volta sozinha.
                self.janela.set_minimized(true);
            }
            "metodo" => {
                // Método de atualização (igual ao WinRAR): vale para
                // os arquivos que ainda vão ser resolvidos e fica
                // como padrão das próximas extrações.
                let politica = texto("politica");
                if ["substituir", "renomear", "pular"].contains(&politica.as_str()) {
                    self.dados.politica = politica.clone();
                    self.salvar();
                    core::log(&format!("metodo de atualizacao: {politica}"));
                }
            }
            "associar" => {
                match std::env::current_exe()
                    .map_err(|e| e.to_string())
                    .and_then(|exe| registro::ativar_associacao(&exe))
                {
                    Ok(()) => {
                        self.dados.associacao_ativada = true;
                        self.salvar();
                        self.aviso = Some(
                            "Integração ativada: duplo clique em .zip/.7z/.rar abre aqui, e o botão direito ganhou \"Compactar com Muse Compactador\" e \"Extrair aqui\"."
                                .to_string(),
                        );
                    }
                    Err(erro) => self.erro = Some(format!("Não consegui integrar: {erro}")),
                }
                self.atualizar_pagina();
            }
            "desassociar" => {
                match registro::desativar_associacao() {
                    Ok(()) => {
                        self.dados.associacao_ativada = false;
                        self.salvar();
                        self.aviso =
                            Some("Integração com o Windows desativada.".to_string());
                    }
                    Err(erro) => self.erro = Some(format!("Não consegui desativar: {erro}")),
                }
                self.atualizar_pagina();
            }
            "juntar_dialogo" => {
                let dialogo = rfd::FileDialog::new()
                    .set_title("Escolher a primeira parte (.001)")
                    .add_filter("Primeira parte", &["001"])
                    .add_filter("Todos os arquivos", &["*"]);
                if let Some(parte) = dialogo.pick_file() {
                    self.operar("Juntando partes…", move |progresso, cancelar| {
                        let remontado = criar::juntar(&parte, progresso, cancelar)?;
                        let info = arquivo::listar(&remontado, None).ok();
                        Ok(PosOperacao {
                            aviso: Some(format!(
                                "Partes remontadas em {}.",
                                remontado.display()
                            )),
                            info: info.map(|i| (i, None)),
                            pasta_destino: remontado.parent().map(|p| p.to_path_buf()),
                            ..Default::default()
                        })
                    });
                }
            }
            "dividir_dialogo" => {
                let mb = comando["mb"].as_u64().unwrap_or(100).max(1);
                let dialogo = rfd::FileDialog::new().set_title("Escolher o arquivo para dividir");
                if let Some(arquivo) = dialogo.pick_file() {
                    self.operar("Dividindo em partes…", move |progresso, cancelar| {
                        let partes =
                            criar::dividir(&arquivo, mb * 1024 * 1024, progresso, cancelar)?;
                        Ok(PosOperacao {
                            aviso: Some(format!(
                                "Dividido em {} parte(s) de até {} MB, ao lado do original.",
                                partes.len(),
                                mb
                            )),
                            pasta_destino: arquivo.parent().map(|p| p.to_path_buf()),
                            ..Default::default()
                        })
                    });
                }
            }
            "abrir_pasta" => {
                let caminho = PathBuf::from(texto("caminho"));
                if let Err(erro) = abrir_com_padrao(&caminho) {
                    self.erro = Some(erro);
                    self.atualizar_pagina();
                }
            }
            "verificar_atualizacao" => {
                atualizacao::spawn_manual_check(self.proxy.clone());
            }
            "aplicar_atualizacao" => {
                if self.ocupado {
                    self.erro = Some(
                        "Termine a operação atual antes de atualizar.".to_string(),
                    );
                    self.atualizar_pagina();
                } else if let Some((versao, caminho)) = self.atualizacao_pronta.clone() {
                    match atualizacao::apply_update(&caminho) {
                        Ok(()) => {
                            core::log(&format!(
                                "atualizacao: reiniciando para a versao {versao}"
                            ));
                            std::process::exit(0);
                        }
                        Err(erro) => {
                            self.erro = Some(erro);
                            self.atualizar_pagina();
                        }
                    }
                }
            }
            "limpar_recentes" => {
                self.dados.recentes.clear();
                self.salvar();
                self.atualizar_pagina();
            }
            "sair" => {
                std::process::exit(0);
            }
            outro => core::log(&format!("comando desconhecido da pagina: {outro}")),
        }
    }

    fn comando_criar(&mut self, comando: &serde_json::Value) {
        if self.itens_criacao.is_empty() {
            self.erro = Some("Escolha pelo menos um arquivo ou pasta para compactar.".to_string());
            self.atualizar_pagina();
            return;
        }
        let mut formato = FormatoCriacao::de_texto(comando["formato"].as_str().unwrap_or("zip"));
        let nivel = comando["nivel"].as_u64().unwrap_or(6) as u32;
        let senha_texto = comando["senha"].as_str().unwrap_or("").to_string();
        let senha = if senha_texto.is_empty() {
            None
        } else {
            Some(senha_texto)
        };
        let comentario = comando["comentario"].as_str().unwrap_or("").to_string();
        let dividir_mb = comando["dividir_mb"].as_u64().unwrap_or(0);
        self.dados.formato_criacao = comando["formato"].as_str().unwrap_or("zip").to_string();
        self.dados.nivel = nivel;
        self.salvar();

        // Nome sugerido: item único usa o nome dele; vários, o da pasta.
        let nome_sugerido = if self.itens_criacao.len() == 1 {
            self.itens_criacao[0]
                .file_stem()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "arquivo".to_string())
        } else {
            self.itens_criacao[0]
                .parent()
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "arquivo".to_string())
        };
        let mut dialogo = rfd::FileDialog::new()
            .set_title("Salvar arquivo compactado")
            .set_file_name(format!("{nome_sugerido}.{}", formato.extensao()))
            .add_filter(formato.nome(), &[formato.extensao()]);
        if let Some(pasta) = self.itens_criacao[0].parent() {
            dialogo = dialogo.set_directory(pasta);
        }
        let Some(mut destino) = dialogo.save_file() else {
            return;
        };
        // Se o usuário trocou a extensão no diálogo, o formato segue.
        let nome_destino = destino
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if nome_destino.ends_with(".7z") {
            formato = FormatoCriacao::SeteZ;
        } else if nome_destino.ends_with(".rar") {
            formato = FormatoCriacao::Rar;
        } else if nome_destino.ends_with(".tar.gz") || nome_destino.ends_with(".tgz") {
            formato = FormatoCriacao::TarGz;
        } else if nome_destino.ends_with(".zip") {
            formato = FormatoCriacao::Zip;
        } else {
            destino.set_extension(formato.extensao());
        }
        let itens = self.itens_criacao.clone();
        let opcoes = OpcoesCriacao {
            formato,
            nivel,
            senha: senha.clone(),
            comentario: if comentario.trim().is_empty() {
                None
            } else {
                Some(comentario)
            },
            dividir_mb: if dividir_mb > 0 { Some(dividir_mb) } else { None },
        };
        self.operar("Compactando…", move |progresso, cancelar| {
            let resultado = criar::criar(&destino, &itens, &opcoes, progresso, cancelar)?;
            let mut aviso = format!(
                "Pronto: {} ({} arquivo(s), {} → {}).",
                resultado
                    .caminho
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                resultado.arquivos,
                core::formatar_tamanho(resultado.bytes_originais),
                core::formatar_tamanho(resultado.tamanho),
            );
            if !resultado.partes.is_empty() {
                aviso.push_str(&format!(
                    "\nDividido em {} parte(s): {} … {}",
                    resultado.partes.len(),
                    resultado.partes[0]
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    resultado
                        .partes
                        .last()
                        .and_then(|p| p.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ));
            }
            // Abre o arquivo recém-criado para conferir (se não dividiu).
            let info = if resultado.partes.is_empty() {
                arquivo::listar(&resultado.caminho, senha.as_deref())
                    .ok()
                    .map(|i| (i, senha.clone()))
            } else {
                None
            };
            Ok(PosOperacao {
                aviso: Some(aviso),
                info,
                pasta_destino: resultado.caminho.parent().map(|p| p.to_path_buf()),
                limpar_criacao: true,
            })
        });
    }

    fn comando_extrair(&mut self, comando: &serde_json::Value) {
        let Some(info) = &self.info else {
            self.erro = Some("Nenhum arquivo aberto para extrair.".to_string());
            self.atualizar_pagina();
            return;
        };
        let caminho_arquivo = info.caminho.clone();
        let politica_texto = comando["politica"].as_str().unwrap_or("renomear");
        self.dados.politica = politica_texto.to_string();
        self.salvar();
        let politica = Politica::de_texto(politica_texto);
        let selecionados: Option<Vec<String>> = comando["selecionados"]
            .as_array()
            .map(|lista| {
                lista
                    .iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            });
        let destino = match comando["destino_tipo"].as_str().unwrap_or("dialogo") {
            "aqui" => caminho_arquivo
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(".")),
            "pasta_nome" => pasta_com_nome_do_arquivo(&caminho_arquivo),
            _ => {
                let mut dialogo = rfd::FileDialog::new().set_title("Extrair para qual pasta?");
                let inicial = if !self.dados.ultima_pasta_extracao.is_empty()
                    && Path::new(&self.dados.ultima_pasta_extracao).is_dir()
                {
                    PathBuf::from(&self.dados.ultima_pasta_extracao)
                } else {
                    caminho_arquivo
                        .parent()
                        .map(|p| p.to_path_buf())
                        .unwrap_or_default()
                };
                if inicial.is_dir() {
                    dialogo = dialogo.set_directory(inicial);
                }
                match dialogo.pick_folder() {
                    Some(pasta) => pasta,
                    None => return,
                }
            }
        };
        let senha = self.senha.clone();
        self.extrair(destino, selecionados, politica, senha);
    }
}

fn resumo_extracao(resultado: &arquivo::ResultadoExtracao) -> String {
    if resultado.cancelado {
        return format!(
            "Extração cancelada ({} arquivo(s) já tinham sido extraídos).",
            resultado.extraidos
        );
    }
    let mut texto = format!(
        "Extraí {} arquivo(s) ({}) para {}.",
        resultado.extraidos,
        core::formatar_tamanho(resultado.bytes),
        resultado.destino.display()
    );
    if resultado.pulados > 0 {
        texto.push_str(&format!("\n{} item(ns) pulado(s).", resultado.pulados));
    }
    if !resultado.erros.is_empty() {
        texto.push_str(&format!(
            "\nProblema(s):\n{}",
            resultado.erros.join("\n")
        ));
    }
    texto
}

/// Pasta ao lado do arquivo, com o nome dele sem a extensão
/// (tira .tar.gz/.tgz inteiros).
fn pasta_com_nome_do_arquivo(arquivo: &Path) -> PathBuf {
    let nome = arquivo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "extraido".to_string());
    let minusculo = nome.to_ascii_lowercase();
    let tronco = if minusculo.ends_with(".tar.gz") {
        &nome[..nome.len() - 7]
    } else if minusculo.ends_with(".tar.xz") {
        &nome[..nome.len() - 7]
    } else {
        Path::new(&nome)
            .file_stem()
            .map(|n| n.to_str().unwrap_or(&nome))
            .unwrap_or(&nome)
    };
    arquivo
        .parent()
        .map(|p| p.join(tronco))
        .unwrap_or_else(|| PathBuf::from(tronco))
}

#[cfg(windows)]
fn abrir_com_padrao(caminho: &Path) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let largo = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let resultado = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            largo("open").as_ptr(),
            largo(&caminho.display().to_string()).as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if resultado as isize > 32 {
        Ok(())
    } else {
        Err(format!(
            "não consegui abrir {} com o programa padrão",
            caminho.display()
        ))
    }
}

#[cfg(not(windows))]
fn abrir_com_padrao(caminho: &Path) -> Result<(), String> {
    std::process::Command::new("xdg-open")
        .arg(caminho)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("abrir {}: {e}", caminho.display()))
}

#[cfg(windows)]
fn caixa_de_mensagem(titulo: &str, texto: &str, erro: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    };
    let largo = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            largo(texto).as_ptr(),
            largo(titulo).as_ptr(),
            MB_OK | if erro { MB_ICONERROR } else { MB_ICONINFORMATION },
        );
    }
}

#[cfg(not(windows))]
fn caixa_de_mensagem(titulo: &str, texto: &str, _erro: bool) {
    eprintln!("{titulo}: {texto}");
}

fn instalar_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let mensagem = core::texto_do_panic(info.payload());
        let local = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "local desconhecido".to_string());
        core::log(&format!("PANIC: {mensagem} em {local}"));
        if !core::panic_sendo_tratado() {
            caixa_de_mensagem(
                "Muse Compactador - erro interno",
                &format!(
                    "Aconteceu um erro interno e o programa vai fechar.\n\n\
                     {mensagem}\n({local})\n\nO registro completo está em:\n{}\n\n\
                     Mande esse log.txt para o Muse olhar.",
                    core::caminho_log().display()
                ),
                true,
            );
        }
    }));
}

/// Modos sem janela (menu de contexto): extrair/testar e sair.
fn modo_sem_janela(modo: &str, arquivo: &Path) -> i32 {
    let cancelar = AtomicBool::new(false);
    let nome = arquivo
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let resultado: Result<String, String> = (|| {
        match modo {
            "--testar" => {
                let teste = arquivo::testar(arquivo, None, &|_, _, _, _, _| {}, &cancelar)?;
                if teste.erros.is_empty() {
                    Ok(format!(
                        "{nome} está íntegro ({} arquivo(s) conferidos).",
                        teste.ok
                    ))
                } else {
                    Err(format!(
                        "Problema(s) em {nome}:\n{}",
                        teste.erros.join("\n")
                    ))
                }
            }
            "--extrair-aqui" | "--extrair-nesta-pasta" => {
                let destino = if modo == "--extrair-aqui" {
                    pasta_com_nome_do_arquivo(arquivo)
                } else {
                    arquivo
                        .parent()
                        .map(|p| p.to_path_buf())
                        .unwrap_or_else(|| PathBuf::from("."))
                };
                let extracao = arquivo::extrair(
                    arquivo,
                    None,
                    &destino,
                    None,
                    Politica::Renomear,
                    &|_, _, _, _, _| {},
                    &cancelar,
                )?;
                if extracao.erros.is_empty() {
                    Ok(resumo_extracao(&extracao))
                } else {
                    Err(resumo_extracao(&extracao))
                }
            }
            _ => Err(format!("modo desconhecido: {modo}")),
        }
    })();
    match resultado {
        Ok(texto) => {
            core::log(&format!("modo {modo} ok: {texto}"));
            caixa_de_mensagem("Muse Compactador", &texto, false);
            0
        }
        Err(erro) if erro == arquivo::ERRO_SENHA_NECESSARIA || erro == arquivo::ERRO_SENHA_ERRADA => {
            caixa_de_mensagem(
                "Muse Compactador",
                &format!(
                    "{nome} é protegido por senha.\n\nAbra o arquivo no Muse Compactador (duplo clique) para digitar a senha."
                ),
                true,
            );
            1
        }
        Err(erro) => {
            core::log(&format!("modo {modo} FALHOU: {erro}"));
            caixa_de_mensagem("Muse Compactador", &erro, true);
            1
        }
    }
}

fn main() {
    instalar_panic_hook();
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    core::log(&format!(
        "Muse Compactador {VERSAO} iniciado (log em {})",
        core::caminho_log().display()
    ));
    if argumentos.first().map(|a| a.as_str()) == Some("--relancar-apos-atualizacao") {
        atualizacao::relaunch_helper();
        return;
    }
    // Modos sem janela do menu de contexto.
    if let Some(modo) = argumentos.first() {
        if ["--extrair-aqui", "--extrair-nesta-pasta", "--testar"].contains(&modo.as_str()) {
            match argumentos.get(1) {
                Some(arquivo) => std::process::exit(modo_sem_janela(modo, Path::new(arquivo))),
                None => {
                    caixa_de_mensagem(
                        "Muse Compactador",
                        "Faltou o arquivo para essa operação.",
                        true,
                    );
                    std::process::exit(1);
                }
            }
        }
    }
    let resultado = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        executar(argumentos)
    }));
    if let Err(payload) = resultado {
        core::log(&format!(
            "programa encerrado por erro interno: {}",
            core::texto_do_panic(&*payload)
        ));
    }
}

fn executar(argumentos: Vec<String>) {
    let dados_dir = core::pasta_dados();
    let _ = std::fs::create_dir_all(&dados_dir);
    let perfil_webview = dados_dir.join("PerfilWebView");
    let _ = std::fs::create_dir_all(&perfil_webview);
    let dados = core::Dados::carregar_de(&core::caminho_dados());

    // O que abrir na largada: --compactar itens, ou um arquivo.
    let mut itens_iniciais: Vec<PathBuf> = Vec::new();
    let mut arquivo_inicial: Option<PathBuf> = None;
    if argumentos.first().map(|a| a.as_str()) == Some("--compactar") {
        itens_iniciais = argumentos[1..].iter().map(PathBuf::from).collect();
        core::log(&format!(
            "abertura: --compactar com {} item(ns)",
            itens_iniciais.len()
        ));
    } else if let Some(primeiro) = argumentos.first() {
        let caminho = PathBuf::from(primeiro);
        if caminho.is_file() && Formato::detectar(&caminho).is_some() {
            arquivo_inicial = Some(caminho);
        } else if caminho.exists() {
            itens_iniciais.push(caminho);
        }
    }

    let event_loop = EventLoopBuilder::<Evento>::with_user_event().build();
    let proxy: EventLoopProxy<Evento> = event_loop.create_proxy();

    let icone_janela = tao::window::Icon::from_rgba(
        include_bytes!("../assets/icone-64.rgba").to_vec(),
        64,
        64,
    )
    .ok();
    let janela = match WindowBuilder::new()
        .with_window_icon(icone_janela)
        .with_title(format!("Muse Compactador {VERSAO} — Edição Leandro"))
        .with_inner_size(LogicalSize::new(1080.0, 700.0))
        .with_min_inner_size(LogicalSize::new(780.0, 520.0))
        .build(&event_loop)
    {
        Ok(janela) => {
            core::log("abertura: janela criada");
            janela
        }
        Err(erro) => {
            core::log(&format!("abertura FALHOU ao criar a janela: {erro}"));
            caixa_de_mensagem(
                "Muse Compactador",
                &format!("Não consegui abrir a janela do programa.\n\n{erro}"),
                true,
            );
            return;
        }
    };

    let html = ui::HTML.replace(
        "__ICONE_BASE64__",
        include_str!("../assets/icone-base64.txt").trim(),
    );
    let mut contexto = WebContext::new(Some(perfil_webview));
    let proxy_pagina = proxy.clone();
    let proxy_arrastar = proxy.clone();
    let pagina = match WebViewBuilder::new_with_web_context(&mut contexto)
        .with_html(html)
        .with_bounds(Rect::default())
        .with_ipc_handler(move |requisicao| {
            let _ = proxy_pagina.send_event(Evento::Pagina(requisicao.body().clone()));
        })
        .with_navigation_handler(|url| {
            let minuscula = url.to_ascii_lowercase();
            minuscula.starts_with("about:") || minuscula.starts_with("data:")
        })
        .with_drag_drop_handler(move |evento| {
            if let DragDropEvent::Drop { paths, .. } = evento {
                let _ = proxy_arrastar.send_event(Evento::Arrastou(paths));
                return true;
            }
            false
        })
        .build_as_child(&janela)
    {
        Ok(pagina) => {
            core::log("abertura: WebView criado, aguardando a interface ficar pronta");
            pagina
        }
        Err(erro) => {
            core::log(&format!(
                "abertura FALHOU ao criar o WebView (WebView2 ausente ou quebrado?): {erro}"
            ));
            caixa_de_mensagem(
                "Muse Compactador",
                &format!(
                    "Não consegui iniciar o motor da janela (WebView2).\n\n\
                     Ele já vem no Windows 11. Se o seu Windows for mais antigo, \
                     instale o \"Microsoft Edge WebView2 Runtime\" no site da \
                     Microsoft e abra o Muse Compactador de novo.\n\nDetalhe: {erro}"
                ),
                true,
            );
            return;
        }
    };

    let modo_inicial = if !itens_iniciais.is_empty() {
        "criar".to_string()
    } else {
        "inicio".to_string()
    };
    let mut app = App {
        janela,
        _contexto: contexto,
        pagina,
        proxy,
        dados,
        modo: modo_inicial,
        info: None,
        senha: None,
        itens_criacao: itens_iniciais,
        ocupado: false,
        titulo_operacao: String::new(),
        cancelar: Arc::new(AtomicBool::new(false)),
        pendente: None,
        pedir_senha: false,
        senha_errada: false,
        aviso: None,
        erro: None,
        pasta_destino: None,
        fuso: core::fuso_local_segundos(),
        status_atualizacao: String::new(),
        atualizacao_pronta: None,
    };
    atualizacao::cleanup_after_update();
    atualizacao::spawn_auto_checks(app.proxy.clone());
    app.ajustar_tamanho();
    app.atualizar_pagina();
    if let Some(arquivo) = arquivo_inicial {
        core::log(&format!("abertura: arquivo do argumento: {}", arquivo.display()));
        app.abrir_arquivo(arquivo, None);
    }
    core::log("abertura: entrando no loop de eventos");

    event_loop.run(move |evento, _alvo, fluxo| {
        *fluxo = ControlFlow::Wait;
        match evento {
            Event::UserEvent(evento) => match evento {
                Evento::Pagina(mensagem) => {
                    if let Err(erro) =
                        core::executar_protegido("comando da pagina", || {
                            app.tratar_comando(&mensagem)
                        })
                    {
                        app.erro = Some(erro);
                        app.atualizar_pagina();
                    }
                }
                Evento::Progresso(titulo, item, item_feitos, item_total, feitos, total) => {
                    app.titulo_operacao = titulo;
                    app.mostrar_progresso(&item, item_feitos, item_total, feitos, total);
                }
                Evento::Concluido(resultado) => {
                    app.concluir(resultado);
                }
                Evento::Arrastou(caminhos) => {
                    app.tratar_arrastou(caminhos);
                }
                Evento::StatusAtualizacao(texto) => {
                    app.status_atualizacao = texto;
                    app.atualizar_pagina();
                }
                Evento::AvisoAtualizacao(texto) => {
                    app.aviso = Some(texto);
                    app.atualizar_pagina();
                }
                Evento::AtualizacaoPronta { versao, caminho } => {
                    app.status_atualizacao = format!(
                        "Versão {versao} baixada e conferida. Reinicie para atualizar."
                    );
                    app.aviso = Some(format!(
                        "Atualização {versao} pronta! Menu Ajuda → Reiniciar para atualizar."
                    ));
                    app.atualizacao_pronta = Some((versao, caminho));
                    app.atualizar_pagina();
                }
            },
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => *fluxo = ControlFlow::Exit,
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    app.ajustar_tamanho();
                }
                _ => {}
            },
            _ => {}
        }
    });
}
