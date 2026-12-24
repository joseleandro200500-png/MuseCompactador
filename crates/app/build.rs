//! Embute o ícone (e as informações de versão) no .exe do Windows,
//! para ele aparecer no Explorer, na barra de tarefas e nos arquivos
//! associados. Fora do Windows, não faz nada.

fn main() {
    println!("cargo:rerun-if-changed=assets/icone.rc");
    println!("cargo:rerun-if-changed=assets/icone.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("assets/icone.rc", embed_resource::NONE)
            .manifest_optional()
            .unwrap();
    }
}
