//! Ida e volta real: criar -> listar -> testar -> extrair -> conferir
//! os bytes, nos três formatos de criação, com e sem senha.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use muse_compactador_core::arquivo::{
    extrair, listar, testar, Politica, ERRO_SENHA_ERRADA, ERRO_SENHA_NECESSARIA,
};
use muse_compactador_core::criar::{criar, juntar, FormatoCriacao, OpcoesCriacao};

fn pasta_teste(nome: &str) -> PathBuf {
    let pasta = std::env::temp_dir().join(format!(
        "muse-compactador-teste-{nome}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&pasta);
    std::fs::create_dir_all(&pasta).unwrap();
    pasta
}

/// Árvore de origem: arquivo solto + pasta com subpasta e binário.
fn montar_origem(raiz: &Path) -> Vec<PathBuf> {
    let solto = raiz.join("leia-me.txt");
    std::fs::write(&solto, "Mercadinho e Padaria Tudo D'Bom\n".repeat(50)).unwrap();
    let pasta = raiz.join("documentos");
    std::fs::create_dir_all(pasta.join("notas")).unwrap();
    std::fs::write(pasta.join("planilha.csv"), "produto;preco\nkuat;10,99\n").unwrap();
    let binario: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(pasta.join("notas").join("dados.bin"), &binario).unwrap();
    std::fs::create_dir_all(pasta.join("vazia")).unwrap();
    vec![solto, pasta]
}

fn conferir_extraido(destino: &Path) {
    let texto = std::fs::read_to_string(destino.join("leia-me.txt")).unwrap();
    assert!(texto.starts_with("Mercadinho"));
    let csv = std::fs::read_to_string(destino.join("documentos/planilha.csv")).unwrap();
    assert!(csv.contains("kuat"));
    let binario = std::fs::read(destino.join("documentos/notas/dados.bin")).unwrap();
    assert_eq!(binario.len(), 200_000);
    assert_eq!(binario[199_999], (199_999u32 % 251) as u8);
    assert!(destino.join("documentos/vazia").is_dir());
}

fn ida_e_volta(formato: FormatoCriacao, senha: Option<&str>, nivel: u32) {
    let nome = format!(
        "{}-{}-{}",
        formato.extensao().replace('.', "-"),
        if senha.is_some() { "senha" } else { "aberto" },
        nivel
    );
    let raiz = pasta_teste(&nome);
    let origem = montar_origem(&raiz);
    let destino_arquivo = raiz.join(format!("saida.{}", formato.extensao()));
    let cancelar = AtomicBool::new(false);
    let opcoes = OpcoesCriacao {
        formato,
        nivel,
        senha: senha.map(|s| s.to_string()),
        comentario: Some("teste do Muse Compactador".to_string()),
        dividir_mb: None,
    };
    let resultado = criar(&destino_arquivo, &origem, &opcoes, &|_, _, _, _, _| {}, &cancelar)
        .unwrap_or_else(|e| panic!("criar {nome}: {e}"));
    assert_eq!(resultado.arquivos, 3);
    assert!(resultado.tamanho > 0);

    // Listar (7Z com senha esconde até os nomes: sem senha, pede).
    if formato == FormatoCriacao::SeteZ && senha.is_some() {
        let erro = listar(&destino_arquivo, None).unwrap_err();
        assert_eq!(erro, ERRO_SENHA_NECESSARIA);
        let erro = listar(&destino_arquivo, Some("errada")).unwrap_err();
        assert_eq!(erro, ERRO_SENHA_ERRADA);
    }
    let info = listar(&destino_arquivo, senha).unwrap();
    assert_eq!(info.total_arquivos(), 3, "listar {nome}");
    assert!(info.entradas.iter().any(|e| e.caminho == "documentos/notas/dados.bin"));

    // Testar integridade.
    let teste = testar(&destino_arquivo, senha, &|_, _, _, _, _| {}, &cancelar).unwrap();
    assert_eq!(teste.ok, 3, "testar {nome}: {:?}", teste.erros);
    assert!(teste.erros.is_empty());

    // Extrair tudo e conferir os bytes.
    let saida = raiz.join("extraido");
    let extracao = extrair(
        &destino_arquivo,
        senha,
        &saida,
        None,
        Politica::Substituir,
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert_eq!(extracao.extraidos, 3, "extrair {nome}: {:?}", extracao.erros);
    assert!(extracao.erros.is_empty());
    conferir_extraido(&saida);

    // Extrair só uma pasta selecionada.
    let saida_parcial = raiz.join("parcial");
    let parcial = extrair(
        &destino_arquivo,
        senha,
        &saida_parcial,
        Some(vec!["documentos/notas".to_string()]),
        Politica::Substituir,
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert_eq!(parcial.extraidos, 1);
    assert!(saida_parcial.join("documentos/notas/dados.bin").exists());
    assert!(!saida_parcial.join("leia-me.txt").exists());

    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn zip_sem_senha() {
    ida_e_volta(FormatoCriacao::Zip, None, 6);
}

#[test]
fn zip_armazenado() {
    ida_e_volta(FormatoCriacao::Zip, None, 0);
}

#[test]
fn zip_com_senha_aes() {
    ida_e_volta(FormatoCriacao::Zip, Some("segredo123"), 9);
    // Sem senha / senha errada pedem a senha, sem extrair nada.
    let raiz = pasta_teste("zip-senha-erros");
    let origem = montar_origem(&raiz);
    let arquivo = raiz.join("protegido.zip");
    let cancelar = AtomicBool::new(false);
    criar(
        &arquivo,
        &origem,
        &OpcoesCriacao {
            formato: FormatoCriacao::Zip,
            nivel: 6,
            senha: Some("certa".to_string()),
            comentario: None,
            dividir_mb: None,
        },
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    let erro = extrair(
        &arquivo,
        None,
        &raiz.join("s1"),
        None,
        Politica::Substituir,
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap_err();
    assert_eq!(erro, ERRO_SENHA_NECESSARIA);
    let erro = extrair(
        &arquivo,
        Some("errada"),
        &raiz.join("s2"),
        None,
        Politica::Substituir,
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap_err();
    assert_eq!(erro, ERRO_SENHA_ERRADA);
    assert!(!raiz.join("s2/leia-me.txt").exists());
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn sete_z_sem_senha() {
    ida_e_volta(FormatoCriacao::SeteZ, None, 6);
}

#[test]
fn sete_z_armazenado() {
    ida_e_volta(FormatoCriacao::SeteZ, None, 0);
}

#[test]
fn sete_z_com_senha() {
    ida_e_volta(FormatoCriacao::SeteZ, Some("segredo123"), 9);
}

#[test]
fn tar_gz() {
    ida_e_volta(FormatoCriacao::TarGz, None, 6);
}

#[test]
fn politicas_de_sobrescrita() {
    let raiz = pasta_teste("politicas");
    let origem = montar_origem(&raiz);
    let arquivo = raiz.join("a.zip");
    let cancelar = AtomicBool::new(false);
    criar(
        &arquivo,
        &origem,
        &OpcoesCriacao {
            formato: FormatoCriacao::Zip,
            nivel: 6,
            senha: None,
            comentario: None,
            dividir_mb: None,
        },
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    let saida = raiz.join("extraido");
    extrair(&arquivo, None, &saida, None, Politica::Substituir, &|_, _, _, _, _| {}, &cancelar).unwrap();
    // Renomear: segunda extração cria "leia-me (1).txt".
    let r = extrair(&arquivo, None, &saida, None, Politica::Renomear, &|_, _, _, _, _| {}, &cancelar)
        .unwrap();
    assert_eq!(r.extraidos, 3);
    assert!(saida.join("leia-me (1).txt").exists());
    // Pular: nada é extraído, tudo pulado.
    let r = extrair(&arquivo, None, &saida, None, Politica::Pular, &|_, _, _, _, _| {}, &cancelar)
        .unwrap();
    assert_eq!(r.extraidos, 0);
    assert_eq!(r.pulados, 3);
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn zip_slip_e_recusado() {
    // ZIP artesanal com "../fora.txt": a extração não pode escapar.
    let raiz = pasta_teste("zip-slip");
    let arquivo = raiz.join("malicioso.zip");
    {
        let saida = std::fs::File::create(&arquivo).unwrap();
        let mut zip = zip::ZipWriter::new(saida);
        let opcoes = zip::write::SimpleFileOptions::default();
        zip.start_file("../fora.txt", opcoes).unwrap();
        use std::io::Write;
        zip.write_all(b"nao pode sair").unwrap();
        zip.start_file("dentro.txt", opcoes).unwrap();
        zip.write_all(b"ok").unwrap();
        zip.finish().unwrap();
    }
    let cancelar = AtomicBool::new(false);
    let saida = raiz.join("extraido");
    let r = extrair(&arquivo, None, &saida, None, Politica::Substituir, &|_, _, _, _, _| {}, &cancelar)
        .unwrap();
    assert_eq!(r.extraidos, 1);
    assert_eq!(r.erros.len(), 1);
    assert!(!raiz.join("fora.txt").exists());
    assert!(saida.join("dentro.txt").exists());
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn dividir_e_juntar() {
    let raiz = pasta_teste("dividir");
    let origem = montar_origem(&raiz);
    let arquivo = raiz.join("grande.zip");
    let cancelar = AtomicBool::new(false);
    // Parte de 1 MB com binário de 200 KB não divide; usa arquivo
    // maior: cria um de 3 MB pouco compressível.
    let grande = raiz.join("grande.bin");
    let dados: Vec<u8> = (0..3_000_000u32)
        .map(|i| ((i.wrapping_mul(2_654_435_761)) >> 13) as u8)
        .collect();
    std::fs::write(&grande, &dados).unwrap();
    let mut itens = origem.clone();
    itens.push(grande);
    let resultado = criar(
        &arquivo,
        &itens,
        &OpcoesCriacao {
            formato: FormatoCriacao::Zip,
            nivel: 0,
            senha: None,
            comentario: None,
            dividir_mb: Some(1),
        },
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert!(resultado.partes.len() >= 3, "partes: {:?}", resultado.partes);
    assert!(!arquivo.exists(), "original some depois de dividir");
    let remontado = juntar(&resultado.partes[0], &|_, _, _, _, _| {}, &cancelar).unwrap();
    assert_eq!(remontado, arquivo);
    let info = listar(&remontado, None).unwrap();
    assert_eq!(info.total_arquivos(), 4);
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn caminho_seguro() {
    use muse_compactador_core::arquivo::caminho_seguro;
    assert!(caminho_seguro("pasta/arquivo.txt").is_ok());
    assert!(caminho_seguro("../fora.txt").is_err());
    assert!(caminho_seguro("/absoluto.txt").is_ok()); // vira relativo
    assert!(caminho_seguro("C:/windows.txt").is_err());
    assert!(caminho_seguro("arquivo.txt:fluxo").is_err());
    assert!(caminho_seguro("NUL").is_err());
    assert!(caminho_seguro("pasta\\arquivo.txt").is_ok());
}

#[test]
fn progresso_e_reportado_durante_a_operacao() {
    // A barra da janela depende disto: callbacks no meio da operação,
    // não só no começo e no fim.
    use std::sync::Mutex;
    let raiz = pasta_teste("progresso");
    let grande = raiz.join("grande.bin");
    let dados: Vec<u8> = (0..32_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(&grande, &dados).unwrap();
    let arquivo = raiz.join("grande.zip");
    let cancelar = AtomicBool::new(false);
    let registros_criar = Mutex::new(Vec::new());
    criar(
        &arquivo,
        std::slice::from_ref(&grande),
        &OpcoesCriacao {
            formato: FormatoCriacao::Zip,
            nivel: 0,
            senha: None,
            comentario: None,
            dividir_mb: None,
        },
        &|item, _item_feitos, _item_total, feitos, total| {
            registros_criar
                .lock()
                .unwrap()
                .push((item.to_string(), feitos, total));
        },
        &cancelar,
    )
    .unwrap();
    let registros = registros_criar.lock().unwrap();
    assert!(registros.len() > 3, "callbacks ao criar: {}", registros.len());
    assert_eq!(registros.last().unwrap().1, 32_000_000);
    assert_eq!(registros.last().unwrap().2, 32_000_000);
    drop(registros);

    let registros_extrair = Mutex::new(Vec::new());
    extrair(
        &arquivo,
        None,
        &raiz.join("saida"),
        None,
        Politica::Substituir,
        &|item, _item_feitos, _item_total, feitos, total| {
            registros_extrair
                .lock()
                .unwrap()
                .push((item.to_string(), feitos, total));
        },
        &cancelar,
    )
    .unwrap();
    let registros = registros_extrair.lock().unwrap();
    assert!(registros.len() > 3, "callbacks ao extrair: {}", registros.len());
    assert!(registros.iter().any(|(_, feitos, _)| *feitos > 0 && *feitos < 8_000_000));
    assert_eq!(registros.last().unwrap().1, 32_000_000);
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn iso9660_e_udf_abrem_e_extraem() {
    let raiz = pasta_teste("iso");
    let origem = raiz.join("origem");
    std::fs::create_dir_all(origem.join("pasta com espaço")).unwrap();
    std::fs::write(origem.join("leiame.txt"), b"conteudo do iso\n").unwrap();
    let grande: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
    std::fs::write(origem.join("pasta com espaço").join("dados.bin"), &grande).unwrap();

    for (nome, udf) in [("teste.iso", false), ("teste-udf.iso", true)] {
        let imagem = raiz.join(nome);
        if udf {
            libmkiso::write_udf(&origem, &imagem).unwrap();
        } else {
            let opcoes = libmkiso::IsoOptions {
                joliet: true,
                rock_ridge: true,
                filename_policy: libmkiso::FilenamePolicy::Mangle,
                ..Default::default()
            };
            libmkiso::write_iso9660_with_options(&origem, &imagem, &opcoes).unwrap();
        }
        let info = listar(&imagem, None).unwrap();
        assert_eq!(info.formato.nome(), "ISO", "{nome}");
        let caminhos: Vec<&str> = info.entradas.iter().map(|e| e.caminho.as_str()).collect();
        assert!(
            caminhos.iter().any(|c| c.ends_with("leiame.txt")),
            "{nome}: {caminhos:?}"
        );
        assert!(
            caminhos.iter().any(|c| c.ends_with("dados.bin")),
            "{nome}: {caminhos:?}"
        );

        let destino = raiz.join(format!("saida-{nome}"));
        let cancelar = AtomicBool::new(false);
        let resultado = extrair(
            &imagem,
            None,
            &destino,
            None,
            Politica::Substituir,
            &|_, _, _, _, _| {},
            &cancelar,
        )
        .unwrap();
        assert!(resultado.erros.is_empty(), "{nome}: {:?}", resultado.erros);
        assert_eq!(resultado.extraidos, 2, "{nome}");
        assert_eq!(
            std::fs::read(destino.join("leiame.txt")).unwrap(),
            b"conteudo do iso\n",
            "{nome}"
        );
        let extraido = std::fs::read(destino.join("pasta com espaço").join("dados.bin"))
            .unwrap_or_else(|_| {
                // ISO9660 puro pode encurtar o nome da pasta; acha pelo arquivo.
                let mut achado = None;
                for entrada in std::fs::read_dir(&destino).unwrap().flatten() {
                    let candidato = entrada.path().join("dados.bin");
                    if candidato.exists() {
                        achado = Some(std::fs::read(candidato).unwrap());
                    }
                }
                achado.expect("dados.bin extraído")
            });
        assert_eq!(extraido, grande, "{nome}");

        let teste = testar(&imagem, None, &|_, _, _, _, _| {}, &cancelar).unwrap();
        assert!(teste.erros.is_empty(), "{nome}: {:?}", teste.erros);
        assert_eq!(teste.ok, 2, "{nome}");
    }
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn rar_cria_abre_extrai_com_e_sem_senha() {
    use muse_compactador_core::arquivo::{ERRO_SENHA_ERRADA, ERRO_SENHA_NECESSARIA};
    let raiz = pasta_teste("rar");
    let origem = raiz.join("origem");
    std::fs::create_dir_all(origem.join("sub")).unwrap();
    std::fs::write(origem.join("a.txt"), b"ola rar\n").unwrap();
    let grande: Vec<u8> = (0..400_000u32).map(|i| (i % 241) as u8).collect();
    std::fs::write(origem.join("sub").join("b.bin"), &grande).unwrap();
    let cancelar = AtomicBool::new(false);

    // Sem senha, com comentário.
    let arquivo = raiz.join("teste.rar");
    let resultado = criar(
        &arquivo,
        std::slice::from_ref(&origem),
        &OpcoesCriacao {
            formato: FormatoCriacao::Rar,
            nivel: 6,
            senha: None,
            comentario: Some("comentário do Leandro".to_string()),
            dividir_mb: None,
        },
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert_eq!(resultado.arquivos, 2);
    let info = listar(&arquivo, None).unwrap();
    assert_eq!(info.formato.nome(), "RAR");
    assert_eq!(info.comentario.as_deref(), Some("comentário do Leandro"));
    assert!(info.entradas.iter().any(|e| e.caminho == "origem/a.txt"));
    assert!(info.entradas.iter().any(|e| e.caminho == "origem/sub/b.bin"));
    let destino = raiz.join("saida");
    let extracao = extrair(
        &arquivo,
        None,
        &destino,
        None,
        Politica::Substituir,
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert!(extracao.erros.is_empty(), "{:?}", extracao.erros);
    assert_eq!(extracao.extraidos, 2);
    assert_eq!(
        std::fs::read(destino.join("origem").join("sub").join("b.bin")).unwrap(),
        grande
    );
    let teste = testar(&arquivo, None, &|_, _, _, _, _| {}, &cancelar).unwrap();
    assert_eq!(teste.ok, 2);
    assert!(teste.erros.is_empty(), "{:?}", teste.erros);

    // Com senha: nem os nomes aparecem sem ela.
    let protegido = raiz.join("protegido.rar");
    criar(
        &protegido,
        std::slice::from_ref(&origem),
        &OpcoesCriacao {
            formato: FormatoCriacao::Rar,
            nivel: 6,
            senha: Some("segredo123".to_string()),
            comentario: None,
            dividir_mb: None,
        },
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert_eq!(
        listar(&protegido, None).unwrap_err(),
        ERRO_SENHA_NECESSARIA
    );
    assert_eq!(
        listar(&protegido, Some("errada")).unwrap_err(),
        ERRO_SENHA_ERRADA
    );
    let info = listar(&protegido, Some("segredo123")).unwrap();
    assert!(info.tem_senha());
    assert_eq!(info.total_arquivos(), 2);
    let destino2 = raiz.join("saida2");
    assert_eq!(
        extrair(
            &protegido,
            None,
            &destino2,
            None,
            Politica::Substituir,
            &|_, _, _, _, _| {},
            &cancelar,
        )
        .unwrap_err(),
        ERRO_SENHA_NECESSARIA
    );
    let extracao = extrair(
        &protegido,
        Some("segredo123"),
        &destino2,
        None,
        Politica::Substituir,
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert!(extracao.erros.is_empty(), "{:?}", extracao.erros);
    assert_eq!(
        std::fs::read(destino2.join("origem").join("a.txt")).unwrap(),
        b"ola rar\n"
    );
    let _ = std::fs::remove_dir_all(&raiz);
}

#[test]
fn rar_em_volumes_abre_pelo_primeiro() {
    let raiz = pasta_teste("rar-volumes");
    let origem = raiz.join("grande.bin");
    // Pouco compressível, para gerar mais de um volume de 1 MB.
    let mut dados = Vec::with_capacity(2_500_000);
    let mut estado = 0x1234_5678u32;
    for _ in 0..2_500_000 {
        estado = estado.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        dados.push((estado >> 24) as u8);
    }
    std::fs::write(&origem, &dados).unwrap();
    let cancelar = AtomicBool::new(false);
    let destino = raiz.join("em-partes.rar");
    let resultado = criar(
        &destino,
        std::slice::from_ref(&origem),
        &OpcoesCriacao {
            formato: FormatoCriacao::Rar,
            nivel: 1,
            senha: None,
            comentario: None,
            dividir_mb: Some(1),
        },
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert!(resultado.partes.len() >= 2, "partes: {:?}", resultado.partes);
    assert!(resultado
        .caminho
        .file_name()
        .unwrap()
        .to_string_lossy()
        .contains(".part01.rar"));
    let info = listar(&resultado.caminho, None).unwrap();
    assert_eq!(info.volumes, resultado.partes.len());
    assert_eq!(info.total_arquivos(), 1);
    let saida = raiz.join("saida");
    let extracao = extrair(
        &resultado.caminho,
        None,
        &saida,
        None,
        Politica::Substituir,
        &|_, _, _, _, _| {},
        &cancelar,
    )
    .unwrap();
    assert!(extracao.erros.is_empty(), "{:?}", extracao.erros);
    assert_eq!(std::fs::read(saida.join("grande.bin")).unwrap(), dados);
    let _ = std::fs::remove_dir_all(&raiz);
}
