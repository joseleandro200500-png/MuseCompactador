//! Integração com o Windows (opcional, ativada pelo usuário na tela
//! Sobre): associação de .zip/.7z/.rar/.tar/.gz/.xz e menu de
//! contexto "Compactar com Muse Compactador".
//!
//! Tudo em HKCU (usuário atual, sem administrador) e reversível pelo
//! botão "Desativar". Nenhuma chave de sistema é tocada.

use std::path::Path;

pub const EXTENSOES: [&str; 8] = [".zip", ".7z", ".rar", ".iso", ".tar", ".gz", ".xz", ".tgz"];
#[cfg(windows)]
const PROG_ID: &str = "MuseCompactador.Arquivo";

#[cfg(not(windows))]
pub fn ativar_associacao(_exe: &Path) -> Result<(), String> {
    Err("integração com o menu do Windows só existe no Windows".to_string())
}

#[cfg(not(windows))]
pub fn desativar_associacao() -> Result<(), String> {
    Err("integração com o menu do Windows só existe no Windows".to_string())
}

#[cfg(not(windows))]
pub fn associacao_ativa() -> bool {
    false
}

#[cfg(windows)]
mod windows_impl {
    use std::path::Path;

    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_OPTION_NON_VOLATILE,
        REG_SZ,
    };
    use windows_sys::Win32::UI::Shell::SHChangeNotify;

    use super::{EXTENSOES, PROG_ID};

    fn largo(texto: &str) -> Vec<u16> {
        texto.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn gravar_valor(chave: &str, nome: Option<&str>, valor: &str) -> Result<(), String> {
        unsafe {
            let mut handle: HKEY = std::ptr::null_mut();
            let resultado = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                largo(chave).as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                std::ptr::null(),
                &mut handle,
                std::ptr::null_mut(),
            );
            if resultado != 0 {
                return Err(format!("registro: criar {chave} falhou (código {resultado})"));
            }
            let bytes: Vec<u8> = largo(valor)
                .iter()
                .flat_map(|u| u.to_le_bytes())
                .collect();
            let nome_largo = nome.map(largo);
            let resultado = RegSetValueExW(
                handle,
                nome_largo
                    .as_ref()
                    .map(|n| n.as_ptr())
                    .unwrap_or(std::ptr::null()),
                0,
                REG_SZ,
                bytes.as_ptr(),
                bytes.len() as u32,
            );
            RegCloseKey(handle);
            if resultado != 0 {
                return Err(format!("registro: gravar {chave} falhou (código {resultado})"));
            }
            Ok(())
        }
    }

    fn ler_valor(chave: &str) -> Option<String> {
        unsafe {
            let mut handle: HKEY = std::ptr::null_mut();
            let resultado = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                largo(chave).as_ptr(),
                0,
                KEY_READ,
                &mut handle,
            );
            if resultado != 0 {
                return None;
            }
            let mut tipo: u32 = 0;
            let mut tamanho: u32 = 0;
            RegQueryValueExW(
                handle,
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut tipo,
                std::ptr::null_mut(),
                &mut tamanho,
            );
            if tamanho == 0 || tamanho > 8192 {
                RegCloseKey(handle);
                return None;
            }
            let mut buffer = vec![0u8; tamanho as usize];
            let resultado = RegQueryValueExW(
                handle,
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut tipo,
                buffer.as_mut_ptr(),
                &mut tamanho,
            );
            RegCloseKey(handle);
            if resultado != 0 {
                return None;
            }
            let unidades: Vec<u16> = buffer
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|u| *u != 0)
                .collect();
            Some(String::from_utf16_lossy(&unidades))
        }
    }

    fn apagar_chave(chave: &str) {
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, largo(chave).as_ptr());
        }
    }

    fn avisar_explorer() {
        unsafe {
            // SHCNE_ASSOCCHANGED / SHCNF_IDLIST
            SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null());
        }
    }

    pub fn ativar(exe: &Path) -> Result<(), String> {
        let exe = exe.display().to_string();
        let base = format!(r"Software\Classes\{PROG_ID}");
        gravar_valor(&base, None, "Arquivo compactado (Muse Compactador)")?;
        gravar_valor(&format!(r"{base}\DefaultIcon"), None, &format!("\"{exe}\",0"))?;
        gravar_valor(
            &format!(r"{base}\shell\open\command"),
            None,
            &format!("\"{exe}\" \"%1\""),
        )?;
        gravar_valor(
            &format!(r"{base}\shell\extrairNestaPasta"),
            None,
            "Extrair aqui (Muse Compactador)",
        )?;
        gravar_valor(
            &format!(r"{base}\shell\extrairNestaPasta\command"),
            None,
            &format!("\"{exe}\" --extrair-nesta-pasta \"%1\""),
        )?;
        gravar_valor(
            &format!(r"{base}\shell\extrairParaPasta"),
            None,
            "Extrair para pasta com o nome do arquivo (Muse Compactador)",
        )?;
        gravar_valor(
            &format!(r"{base}\shell\extrairParaPasta\command"),
            None,
            &format!("\"{exe}\" --extrair-aqui \"%1\""),
        )?;
        for extensao in EXTENSOES {
            gravar_valor(&format!(r"Software\Classes\{extensao}"), None, PROG_ID)?;
        }
        // Menu de contexto: arquivos e pastas.
        for alvo in [r"Software\Classes\*\shell\MuseCompactador",
                     r"Software\Classes\Directory\shell\MuseCompactador"] {
            gravar_valor(alvo, None, "Compactar com Muse Compactador")?;
            gravar_valor(alvo, Some("Icon"), &exe)?;
            gravar_valor(
                &format!(r"{alvo}\command"),
                None,
                &format!("\"{exe}\" --compactar \"%1\""),
            )?;
        }
        avisar_explorer();
        Ok(())
    }

    pub fn desativar() -> Result<(), String> {
        // Só apaga a extensão se ela ainda apontar para nós.
        for extensao in EXTENSOES {
            let chave = format!(r"Software\Classes\{extensao}");
            if ler_valor(&chave).as_deref() == Some(PROG_ID) {
                apagar_chave(&chave);
            }
        }
        apagar_chave(&format!(r"Software\Classes\{PROG_ID}"));
        apagar_chave(r"Software\Classes\*\shell\MuseCompactador");
        apagar_chave(r"Software\Classes\Directory\shell\MuseCompactador");
        avisar_explorer();
        Ok(())
    }

    pub fn ativa() -> bool {
        ler_valor(&format!(r"Software\Classes\{PROG_ID}")).is_some()
    }
}

#[cfg(windows)]
pub fn ativar_associacao(exe: &Path) -> Result<(), String> {
    windows_impl::ativar(exe)
}

#[cfg(windows)]
pub fn desativar_associacao() -> Result<(), String> {
    windows_impl::desativar()
}

#[cfg(windows)]
pub fn associacao_ativa() -> bool {
    windows_impl::ativa()
}
