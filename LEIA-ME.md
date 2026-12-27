# Muse Compactador 0.2.3 — Edição Leandro

Compactador de arquivos estilo WinRAR, **100% original em Rust**, num
único `MuseCompactador.exe`. Recriação inspirada nas funções do
WinRAR; nenhum código da RARLAB, não é fork do WinRAR.

## O que faz

**Abre, lista, extrai e testa:** ZIP, 7Z, RAR do 1.3 ao 7
(inclusive multivolume e **com senha**, cabeçalho criptografado
incluído), ISO (UDF — inclusive ISO do Windows com arquivo maior
que 4 GB — e ISO9660/Joliet/Rock Ridge), TAR, TAR.GZ, TAR.XZ, GZ
e XZ.

**Cria:** ZIP, 7Z, RAR e TAR.GZ, com:

- nível de compressão (armazenar, rápido, normal, máximo);
- senha no ZIP, 7Z e RAR (no 7Z e no RAR, nem os nomes dos
  arquivos aparecem sem a senha);
- comentário no ZIP e no RAR;
- divisão em partes (.001, .002…) com remontagem em
  Ferramentas → Juntar partes; no RAR, volumes nativos
  (.part01.rar, .part02.rar…) que abrem direto.

**Também tem:**

- arrastar e soltar (arquivo compactado abre; arquivos comuns viram
  um novo compactado);
- navegação por pastas dentro do arquivo, busca, ordenação,
  seleção múltipla (Ctrl/Shift/Ctrl+A), duplo clique abre o item
  com o programa padrão do Windows;
- extrair para pasta escolhida, para pasta com o nome do arquivo ou
  na mesma pasta, com política de sobrescrita (renomear, substituir
  ou pular);
- progresso com cancelamento; erros aparecem na tela, nunca fecha
  em silêncio;
- ícone próprio embutido no .exe (Explorer, barra de tarefas e
  arquivos associados mostram a caixinha azul e âmbar);
- recentes, preferências salvas, log em
  `%LOCALAPPDATA%\MuseCompactador\log.txt` (senhas nunca são
  registradas nem salvas);
- integração opcional com o Windows (botão em Ajuda → Sobre):
  duplo clique em .zip/.7z/.rar abre aqui e o botão direito ganha
  "Compactar com Muse Compactador" e "Extrair aqui". Só para o
  usuário atual (HKCU), sem administrador, reversível.

## Limites honestos desta versão

- O RAR é lido e criado pela biblioteca `rars` (Rust puro,
  Apache-2.0), projeto jovem: comprime mais devagar que o WinRAR,
  embora extraia rápido. Criamos RAR 5, o formato atual.
- Adicionar/remover itens de um arquivo já criado, renomear item e
  editar comentário ficam para a próxima versão.
- No 7Z, o nível "Armazenar" usa o preset mais rápido do LZMA2 (o
  escritor 7z em Rust não tem modo sem compressão).
- ZIP com compressão BZIP2/ZSTD de outros programas não abre (o
  suporte foi deixado de fora para manter tudo em Rust puro, sem
  biblioteca em C). ZIP comum (Deflate), Deflate64, LZMA e PPMd
  abrem normalmente.
- Arquivo dividido em partes (.001) precisa ser remontado antes
  (Ferramentas → Juntar partes); arrastar a parte .001 para a
  janela já remonta e abre.
- O menu de contexto com vários arquivos selecionados abre uma
  janela por arquivo (limite do Windows sem extensão de shell).

## Segurança

- Caminhos internos maliciosos (`../`, absoluto, `C:`, fluxo
  alternativo, nome reservado) são recusados: a extração nunca
  escapa da pasta de destino.
- Links simbólicos dentro do arquivo não são criados.
- Teto de 64 GB extraídos por operação contra zip-bomb.
- Extração grava em arquivo temporário e só renomeia no sucesso:
  uma falha no meio não destrói o arquivo que já existia.
- A senha é conferida antes de extrair qualquer coisa.

## Bibliotecas (todas Rust puro)

- `zip` (MIT), `sevenz-rust` (Apache-2.0), `libmkiso` (MIT,
  ISO/UDF), `rars` (Apache-2.0, RAR completo sem código da
  RARLAB), `tar`, `flate2`,
  `lzma-rust2`, `tao`/`wry` (janela WebView2), `rfd` (diálogos).

## Compilar

```sh
./compilar-windows.sh   # gera MuseCompactador.exe (Windows x64, x86-64-v2)
cargo test -p muse-compactador-core
```

O .exe é universal (x86-64-v2): roda no PC de casa e no da empresa.
Precisa do WebView2, que já vem no Windows 11. Não é assinado, então
o SmartScreen pode avisar na primeira abertura ("Mais informações"
→ "Executar assim mesmo").
