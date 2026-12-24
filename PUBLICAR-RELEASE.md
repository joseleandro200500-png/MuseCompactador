# Publicar uma release (atualização automática)

O Muse Compactador verifica `joseleandro200500-png/MuseCompactador`
ao abrir e a cada 6 horas (Ajuda → Verificar atualizações força).
Para publicar uma versão nova:

1. Suba a versão em `crates/app/Cargo.toml`, `crates/core/Cargo.toml`
   e `crates/app/assets/icone.rc`, compile com `./compilar-windows.sh`.
2. Gere o hash: `sha256sum MuseCompactador.exe > MuseCompactador.exe.sha256`
3. Crie a release com a tag `vX.Y.Z` anexando **os dois** arquivos:
   `MuseCompactador.exe` e `MuseCompactador.exe.sha256`.
   Sem o .sha256 o app recusa a atualização por segurança.
4. Quem tiver a versão anterior recebe o aviso no programa e clica
   em "Reiniciar para atualizar". Nada troca sem o clique.
