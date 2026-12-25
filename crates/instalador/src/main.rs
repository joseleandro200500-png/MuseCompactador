//! Instalador completo do Muse Compactador para Windows.
//!
//! Um único .exe: traz o programa embutido, instala em
//! %LOCALAPPDATA%\Programs\MuseCompactador (sem administrador),
//! cria atalhos (Área de Trabalho e Menu Iniciar), integra ao
//! Windows (associação de arquivos + menu de contexto, opcional),
//! registra no "Aplicativos instalados" e deixa um desinstalador.
//! O mesmo arquivo, copiado como Desinstalar.exe e chamado com
//! --desinstalar, remove tudo.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use muse_compactador_core::{self as core, registro};
use tao::{
    dpi::LogicalSize,
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy},
    window::WindowBuilder,
};
use wry::{Rect, WebContext, WebViewBuilder};

const VERSAO: &str = env!("CARGO_PKG_VERSION");
const PROGRAMA: &[u8] = include_bytes!("../../../MuseCompactador.exe");

fn pasta_instalacao() -> PathBuf {
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    PathBuf::from(local)
        .join("Programs")
        .join("MuseCompactador")
}

fn pasta_menu_iniciar() -> PathBuf {
    let appdata = std::env::var("APPDATA").unwrap_or_default();
    PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
}

fn pasta_area_trabalho() -> PathBuf {
    let perfil = std::env::var("USERPROFILE").unwrap_or_default();
    PathBuf::from(perfil).join("Desktop")
}

fn criar_atalho(destino_lnk: &Path, alvo: &Path, descricao: &str) -> Result<(), String> {
    // WScript.Shell via PowerShell oculto: jeito confiável de criar
    // .lnk sem COM manual. Aspas simples escapadas dobrando.
    let esc = |p: &Path| p.display().to_string().replace('\'', "''");
    let script = format!(
        "$s=(New-Object -ComObject WScript.Shell).CreateShortcut('{}');\
         $s.TargetPath='{}';$s.WorkingDirectory='{}';\
         $s.IconLocation='{},0';$s.Description='{}';$s.Save()",
        esc(destino_lnk),
        esc(alvo),
        esc(alvo.parent().unwrap_or(alvo)),
        esc(alvo),
        descricao.replace('\'', "''"),
    );
    let status = std::process::Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", &script])
        .status()
        .map_err(|e| format!("atalho: {e}"))?;
    if status.success() && destino_lnk.exists() {
        Ok(())
    } else {
        Err(format!("não consegui criar o atalho {}", destino_lnk.display()))
    }
}

#[cfg(windows)]
mod registro_desinstalacao {
    use std::path::Path;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
        KEY_WRITE, REG_DWORD, REG_SZ,
    };

    const CHAVE: &str =
        "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\MuseCompactador";

    fn largo(texto: &str) -> Vec<u16> {
        texto.encode_utf16().chain([0]).collect()
    }

    pub fn registrar(pasta: &Path, versao: &str, tamanho_kb: u32) -> Result<(), String> {
        unsafe {
            let mut chave: HKEY = std::ptr::null_mut();
            let caminho = largo(CHAVE);
            let rc = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                caminho.as_ptr(),
                0,
                std::ptr::null(),
                0,
                KEY_WRITE,
                std::ptr::null(),
                &mut chave,
                std::ptr::null_mut(),
            );
            if rc != 0 {
                return Err(format!("registro de desinstalação: erro {rc}"));
            }
            let texto = |nome: &str, valor: &str| {
                let n = largo(nome);
                let v = largo(valor);
                RegSetValueExW(
                    chave,
                    n.as_ptr(),
                    0,
                    REG_SZ,
                    v.as_ptr() as *const u8,
                    (v.len() * 2) as u32,
                );
            };
            let numero = |nome: &str, valor: u32| {
                let n = largo(nome);
                RegSetValueExW(
                    chave,
                    n.as_ptr(),
                    0,
                    REG_DWORD,
                    &valor as *const u32 as *const u8,
                    4,
                );
            };
            let exe = pasta.join("MuseCompactador.exe");
            let desinstalar = pasta.join("Desinstalar.exe");
            texto("DisplayName", "Muse Compactador");
            texto("DisplayVersion", versao);
            texto("Publisher", "Muse — Edição Leandro");
            texto("InstallLocation", &pasta.display().to_string());
            texto("DisplayIcon", &format!("{},0", exe.display()));
            texto(
                "UninstallString",
                &format!("\"{}\" --desinstalar", desinstalar.display()),
            );
            texto(
                "URLInfoAbout",
                "https://github.com/joseleandro200500-png/MuseCompactador",
            );
            numero("EstimatedSize", tamanho_kb);
            numero("NoModify", 1);
            numero("NoRepair", 1);
            RegCloseKey(chave);
        }
        Ok(())
    }

    pub fn remover() {
        unsafe {
            let caminho = largo(CHAVE);
            RegDeleteKeyW(HKEY_CURRENT_USER, caminho.as_ptr());
        }
    }
}

#[cfg(not(windows))]
mod registro_desinstalacao {
    use std::path::Path;
    pub fn registrar(_pasta: &Path, _versao: &str, _tamanho_kb: u32) -> Result<(), String> {
        Ok(())
    }
    pub fn remover() {}
}

struct Opcoes {
    area_trabalho: bool,
    menu_iniciar: bool,
    integrar: bool,
    abrir_no_fim: bool,
}

fn instalar(opcoes: &Opcoes, progresso: &dyn Fn(&str, u32)) -> Result<PathBuf, String> {
    let pasta = pasta_instalacao();
    progresso("Criando a pasta de instalação…", 10);
    std::fs::create_dir_all(&pasta)
        .map_err(|e| format!("não consegui criar {}: {e}", pasta.display()))?;

    progresso("Copiando o Muse Compactador…", 35);
    let exe = pasta.join("MuseCompactador.exe");
    // Se estiver rodando, o Windows bloqueia sobrescrever: grava ao
    // lado e troca por renomeação (o .old sai na próxima abertura
    // pelo próprio atualizador do programa).
    let temporario = pasta.join("MuseCompactador.exe.novo");
    std::fs::write(&temporario, PROGRAMA).map_err(|e| format!("copiar programa: {e}"))?;
    if exe.exists() {
        let antigo = pasta.join("MuseCompactador.exe.old");
        let _ = std::fs::remove_file(&antigo);
        std::fs::rename(&exe, &antigo)
            .map_err(|e| format!("o Muse Compactador está aberto? Feche e tente de novo ({e})"))?;
    }
    std::fs::rename(&temporario, &exe).map_err(|e| format!("instalar programa: {e}"))?;

    progresso("Instalando o desinstalador…", 55);
    let eu = std::env::current_exe().map_err(|e| e.to_string())?;
    let desinstalar = pasta.join("Desinstalar.exe");
    if eu != desinstalar {
        std::fs::copy(&eu, &desinstalar).map_err(|e| format!("desinstalador: {e}"))?;
    }

    if opcoes.menu_iniciar {
        progresso("Criando atalho no Menu Iniciar…", 70);
        let _ = criar_atalho(
            &pasta_menu_iniciar().join("Muse Compactador.lnk"),
            &exe,
            "Compactador de arquivos em Rust",
        );
    }
    if opcoes.area_trabalho {
        progresso("Criando atalho na Área de Trabalho…", 80);
        let _ = criar_atalho(
            &pasta_area_trabalho().join("Muse Compactador.lnk"),
            &exe,
            "Compactador de arquivos em Rust",
        );
    }
    if opcoes.integrar {
        progresso("Integrando ao Windows (duplo clique e botão direito)…", 90);
        registro::ativar_associacao(&exe)?;
    }
    progresso("Registrando nos Aplicativos instalados…", 96);
    registro_desinstalacao::registrar(&pasta, VERSAO, (PROGRAMA.len() / 1024) as u32)?;
    progresso("Concluído!", 100);
    core::log(&format!(
        "instalador: Muse Compactador {VERSAO} instalado em {}",
        pasta.display()
    ));
    Ok(exe)
}

fn desinstalar() -> Result<(), String> {
    let pasta = pasta_instalacao();
    let _ = registro::desativar_associacao();
    registro_desinstalacao::remover();
    let _ = std::fs::remove_file(pasta_menu_iniciar().join("Muse Compactador.lnk"));
    let _ = std::fs::remove_file(pasta_area_trabalho().join("Muse Compactador.lnk"));
    // Apaga os arquivos; o próprio Desinstalar.exe sai por um cmd
    // atrasado, porque um programa não apaga a si mesmo rodando.
    for nome in [
        "MuseCompactador.exe",
        "MuseCompactador.exe.old",
        "MuseCompactador.exe.update",
        "MuseCompactador.exe.novo",
    ] {
        let _ = std::fs::remove_file(pasta.join(nome));
    }
    let comando = format!(
        "ping 127.0.0.1 -n 3 > nul & rmdir /s /q \"{}\"",
        pasta.display()
    );
    let _ = std::process::Command::new("cmd")
        .args(["/C", &comando])
        .spawn();
    core::log("instalador: Muse Compactador desinstalado");
    Ok(())
}

#[cfg(windows)]
fn caixa(titulo: &str, texto: &str, erro: bool) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
    };
    let largo = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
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
fn caixa(_titulo: &str, _texto: &str, _erro: bool) {}

#[derive(Debug)]
enum Evento {
    Pagina(String),
    Progresso(String, u32),
    Terminou(Result<PathBuf, String>, bool),
}

fn pagina_html() -> String {
    let icone = include_str!("../assets/icone-base64.txt").trim();
    HTML.replace("__ICONE__", icone)
        .replace("__VERSAO__", VERSAO)
        .replace("__PASTA__", &pasta_instalacao().display().to_string())
}

const HTML: &str = r#"<!DOCTYPE html><html lang="pt-BR"><head><meta charset="utf-8">
<style>
*{box-sizing:border-box;margin:0;font-family:"Segoe UI",system-ui,sans-serif}
body{background:#f1f5f9;color:#0f172a;padding:26px 30px;user-select:none}
.topo{display:flex;gap:18px;align-items:center;margin-bottom:18px}
.topo img{width:76px;height:76px}
h1{font-size:23px} .sub{color:#475569;font-size:13.5px;margin-top:3px;line-height:1.5}
.cartao{background:#fff;border:1px solid #e2e8f0;border-radius:14px;padding:16px 18px;margin-bottom:14px}
.pasta{font-size:13px;color:#334155;word-break:break-all}
.pasta b{color:#0f172a}
label{display:flex;gap:10px;align-items:flex-start;padding:7px 0;font-size:14px;cursor:pointer}
label small{display:block;color:#64748b;font-size:12px;margin-top:1px}
input[type=checkbox]{width:17px;height:17px;margin-top:1px;accent-color:#2563eb}
.barra-fundo{height:12px;background:#e2e8f0;border-radius:99px;overflow:hidden;margin:8px 0}
#barra{height:100%;width:0;background:linear-gradient(90deg,#2563eb,#f59e0b);transition:width .25s}
#status{font-size:13px;color:#475569;min-height:18px}
.botoes{display:flex;justify-content:flex-end;gap:10px;margin-top:6px}
button{border:0;border-radius:10px;padding:11px 22px;font-size:14.5px;font-weight:600;cursor:pointer}
.primario{background:#2563eb;color:#fff}.primario:disabled{background:#94a3b8;cursor:default}
.secundario{background:#e2e8f0;color:#0f172a}
#erro{display:none;background:#fef2f2;border:1px solid #fecaca;color:#b91c1c;border-radius:12px;padding:12px 14px;font-size:13.5px;margin-bottom:14px;white-space:pre-wrap}
#sucesso{display:none;background:#f0fdf4;border:1px solid #bbf7d0;color:#166534;border-radius:12px;padding:12px 14px;font-size:14px;margin-bottom:14px}
</style></head><body>
<div class="topo"><img src="data:image/png;base64,__ICONE__">
<div><h1>Instalar o Muse Compactador __VERSAO__</h1>
<div class="sub">Compactador de arquivos 100% em Rust, estilo WinRAR — abre e cria
ZIP, 7Z e RAR (com senha), abre ISO e TAR. Instalação só para o teu usuário,
sem senha de administrador.</div></div></div>
<div id="erro"></div><div id="sucesso"></div>
<div class="cartao"><div class="pasta">Instalar em:<br><b>__PASTA__</b></div></div>
<div class="cartao" id="opcoes">
<label><input type="checkbox" id="integrar" checked><span>Integrar ao Windows
<small>Duplo clique em .zip, .7z, .rar e .iso abre aqui; botão direito ganha
“Compactar com Muse Compactador” e “Extrair aqui”. Reversível.</small></span></label>
<label><input type="checkbox" id="menu" checked><span>Atalho no Menu Iniciar</span></label>
<label><input type="checkbox" id="area" checked><span>Atalho na Área de Trabalho</span></label>
<label><input type="checkbox" id="abrir" checked><span>Abrir o Muse Compactador ao terminar</span></label>
</div>
<div class="cartao" id="progresso" style="display:none">
<div id="status">Preparando…</div><div class="barra-fundo"><div id="barra"></div></div>
</div>
<div class="botoes">
<button class="secundario" id="cancelar" onclick="enviar({cmd:'sair'})">Cancelar</button>
<button class="primario" id="instalar" onclick="instalar()">Instalar</button>
</div>
<script>
function enviar(o){window.ipc.postMessage(JSON.stringify(o))}
function instalar(){
  document.getElementById("instalar").disabled=true;
  document.getElementById("cancelar").disabled=true;
  document.getElementById("opcoes").style.opacity=.55;
  document.getElementById("progresso").style.display="block";
  enviar({cmd:"instalar",
    integrar:document.getElementById("integrar").checked,
    menu:document.getElementById("menu").checked,
    area:document.getElementById("area").checked,
    abrir:document.getElementById("abrir").checked});
}
window.__progresso=function(texto,pct){
  document.getElementById("status").textContent=texto;
  document.getElementById("barra").style.width=pct+"%";
};
window.__terminou=function(ok,mensagem){
  document.getElementById("progresso").style.display="none";
  document.getElementById("cancelar").disabled=false;
  document.getElementById("cancelar").textContent="Fechar";
  const botao=document.getElementById("instalar");
  if(ok){
    const s=document.getElementById("sucesso");
    s.style.display="block";s.textContent=mensagem;
    botao.textContent="Concluir";botao.disabled=false;
    botao.onclick=function(){enviar({cmd:"sair"})};
  }else{
    const e=document.getElementById("erro");
    e.style.display="block";e.textContent=mensagem;
    botao.textContent="Tentar de novo";botao.disabled=false;
    document.getElementById("opcoes").style.opacity=1;
  }
};
</script></body></html>"#;

fn main() {
    let argumentos: Vec<String> = std::env::args().skip(1).collect();
    if argumentos.iter().any(|a| a == "--desinstalar") {
        match desinstalar() {
            Ok(()) => caixa(
                "Muse Compactador",
                "Muse Compactador desinstalado.\n\nAs tuas preferências em %LOCALAPPDATA%\\MuseCompactador foram mantidas; apague a pasta se quiser removê-las também.",
                false,
            ),
            Err(erro) => caixa("Muse Compactador", &erro, true),
        }
        return;
    }
    if argumentos.iter().any(|a| a == "--silencioso" || a == "/S") {
        let opcoes = Opcoes {
            area_trabalho: true,
            menu_iniciar: true,
            integrar: true,
            abrir_no_fim: false,
        };
        if let Err(erro) = instalar(&opcoes, &|_, _| {}) {
            core::log(&format!("instalador silencioso falhou: {erro}"));
            std::process::exit(1);
        }
        return;
    }
    janela();
}

fn janela() {
    let event_loop = EventLoopBuilder::<Evento>::with_user_event().build();
    let proxy: EventLoopProxy<Evento> = event_loop.create_proxy();
    let icone = tao::window::Icon::from_rgba(
        include_bytes!("../assets/icone-64.rgba").to_vec(),
        64,
        64,
    )
    .ok();
    let janela = match WindowBuilder::new()
        .with_window_icon(icone)
        .with_title(format!("Instalar o Muse Compactador {VERSAO}"))
        .with_inner_size(LogicalSize::new(640.0, 560.0))
        .with_resizable(false)
        .build(&event_loop)
    {
        Ok(j) => j,
        Err(erro) => {
            caixa("Muse Compactador", &format!("Não consegui abrir o instalador.\n\n{erro}"), true);
            return;
        }
    };
    let dados_dir = core::pasta_dados();
    let _ = std::fs::create_dir_all(&dados_dir);
    let mut contexto = WebContext::new(Some(dados_dir.join("PerfilInstalador")));
    let proxy_pagina = proxy.clone();
    let pagina = match WebViewBuilder::new_with_web_context(&mut contexto)
        .with_html(pagina_html())
        .with_bounds(Rect::default())
        .with_ipc_handler(move |requisicao| {
            let _ = proxy_pagina.send_event(Evento::Pagina(requisicao.body().clone()));
        })
        .build_as_child(&janela)
    {
        Ok(p) => p,
        Err(erro) => {
            caixa(
                "Muse Compactador",
                &format!("Não consegui iniciar o motor da janela (WebView2).\n\nEle já vem no Windows 11.\n\nDetalhe: {erro}"),
                true,
            );
            return;
        }
    };
    let ajustar = |janela: &tao::window::Window, pagina: &wry::WebView| {
        let tamanho = janela.inner_size();
        let _ = pagina.set_bounds(Rect {
            position: tao::dpi::PhysicalPosition::new(0, 0).into(),
            size: tamanho.into(),
        });
    };
    ajustar(&janela, &pagina);

    event_loop.run(move |evento, _alvo, fluxo| {
        *fluxo = ControlFlow::Wait;
        match evento {
            Event::UserEvent(Evento::Pagina(mensagem)) => {
                let valor: serde_json::Value =
                    serde_json::from_str(&mensagem).unwrap_or_default();
                match valor["cmd"].as_str().unwrap_or("") {
                    "sair" => *fluxo = ControlFlow::Exit,
                    "instalar" => {
                        let opcoes = Opcoes {
                            area_trabalho: valor["area"].as_bool().unwrap_or(true),
                            menu_iniciar: valor["menu"].as_bool().unwrap_or(true),
                            integrar: valor["integrar"].as_bool().unwrap_or(true),
                            abrir_no_fim: valor["abrir"].as_bool().unwrap_or(true),
                        };
                        let proxy = proxy.clone();
                        std::thread::spawn(move || {
                            let proxy_progresso = proxy.clone();
                            let resultado = instalar(&opcoes, &move |texto, pct| {
                                let _ = proxy_progresso
                                    .send_event(Evento::Progresso(texto.to_string(), pct));
                            });
                            let _ = proxy
                                .send_event(Evento::Terminou(resultado, opcoes.abrir_no_fim));
                        });
                    }
                    _ => {}
                }
            }
            Event::UserEvent(Evento::Progresso(texto, pct)) => {
                let texto_json = serde_json::to_string(&texto).unwrap_or_default();
                let _ = pagina.evaluate_script(&format!(
                    "window.__progresso && window.__progresso({texto_json},{pct})"
                ));
            }
            Event::UserEvent(Evento::Terminou(resultado, abrir)) => match resultado {
                Ok(exe) => {
                    if abrir {
                        let _ = std::process::Command::new(&exe).spawn();
                    }
                    let mensagem = format!(
                        "Muse Compactador {VERSAO} instalado com sucesso!\nAtualizações futuras chegam sozinhas pelo próprio programa."
                    );
                    let mensagem_json = serde_json::to_string(&mensagem).unwrap_or_default();
                    let _ = pagina.evaluate_script(&format!(
                        "window.__terminou && window.__terminou(true,{mensagem_json})"
                    ));
                }
                Err(erro) => {
                    let mensagem = format!("A instalação falhou:\n{erro}");
                    let mensagem_json = serde_json::to_string(&mensagem).unwrap_or_default();
                    let _ = pagina.evaluate_script(&format!(
                        "window.__terminou && window.__terminou(false,{mensagem_json})"
                    ));
                }
            },
            Event::WindowEvent { event, .. } => match event {
                WindowEvent::CloseRequested => *fluxo = ControlFlow::Exit,
                WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    ajustar(&janela, &pagina)
                }
                _ => {}
            },
            _ => {}
        }
    });
}
