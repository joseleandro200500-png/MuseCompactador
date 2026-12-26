//! Criação manual para conferência com ferramentas externas.
//! Uso: cargo run -p muse-compactador-core --example criar -- <destino> <formato> <itens...>

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use muse_compactador_core::criar::{criar, FormatoCriacao, OpcoesCriacao};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let destino = PathBuf::from(args.first().expect("informe o destino"));
    let formato = FormatoCriacao::de_texto(args.get(1).expect("informe o formato"));
    let itens: Vec<PathBuf> = args[2..].iter().map(PathBuf::from).collect();
    let cancelar = AtomicBool::new(false);
    let resultado = criar(
        &destino,
        &itens,
        &OpcoesCriacao {
            formato,
            nivel: 6,
            senha: None,
            comentario: Some("criado pelo Muse Compactador".to_string()),
            dividir_mb: None,
        },
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .expect("criar");
    println!(
        "criado: {} ({} arquivos, {} -> {} bytes)",
        resultado.caminho.display(),
        resultado.arquivos,
        resultado.bytes_originais,
        resultado.tamanho
    );
}
