//! Conferência manual: lista e extrai um arquivo compactado.
//! Uso: cargo run -p muse-compactador-core --example conferir -- <arquivo> [pasta-saida] [senha]

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use muse_compactador_core::arquivo::{extrair, listar, testar, Politica};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arquivo = PathBuf::from(args.first().expect("informe o arquivo"));
    let saida = args.get(1).map(PathBuf::from);
    let senha = args.get(2).map(|s| s.as_str());
    let cancelar = AtomicBool::new(false);
    match listar(&arquivo, senha) {
        Ok(info) => {
            println!(
                "{} | {} | {} arquivos, {} pastas, {} bytes no arquivo",
                arquivo.display(),
                info.formato.nome(),
                info.total_arquivos(),
                info.total_pastas(),
                info.tamanho_arquivo
            );
            for entrada in &info.entradas {
                println!(
                    "  {} {} ({} bytes{})",
                    if entrada.pasta { "[pasta]" } else { "       " },
                    entrada.caminho,
                    entrada.tamanho,
                    if entrada.criptografado { ", com senha" } else { "" }
                );
            }
        }
        Err(erro) => {
            println!("LISTAR FALHOU: {erro}");
            std::process::exit(1);
        }
    }
    match testar(&arquivo, senha, &|_, _, _, _, _| {}, &cancelar) {
        Ok(teste) => println!("TESTE: {} ok, erros: {:?}", teste.ok, teste.erros),
        Err(erro) => println!("TESTE FALHOU: {erro}"),
    }
    if let Some(saida) = saida {
        match extrair(
            &arquivo,
            senha,
            &saida,
            None,
            Politica::Substituir,
            &|_, _, _, _, _| {},
            &cancelar,
        ) {
            Ok(r) => println!(
                "EXTRAIU: {} arquivos, {} bytes, erros: {:?}",
                r.extraidos, r.bytes, r.erros
            ),
            Err(erro) => println!("EXTRAIR FALHOU: {erro}"),
        }
    }
}
