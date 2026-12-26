//! Página da janela (HTML/CSS/JS embutidos). Ela só desenha e manda
//! comandos em JSON; quem compacta/extrai é o Rust (crates/core),
//! que devolve o estado por window.__estado(json) e o progresso por
//! window.__progresso(json).

pub const HTML: &str = r##"<!DOCTYPE html>
<html lang="pt-BR">
<head>
<meta charset="utf-8">
<title>Muse Compactador</title>
<style>
  * { box-sizing: border-box; margin: 0; padding: 0; }
  :root {
    --fundo: #eef1f6; --painel: #ffffff; --borda: #d5dbe6;
    --texto: #1c2433; --suave: #64748b; --azul: #2563eb; --azul-escuro: #1d4ed8;
    --verde: #16a34a; --vermelho: #dc2626; --selecao: #dbeafe;
  }
  html, body { height: 100%; }
  body {
    font-family: "Segoe UI", system-ui, sans-serif; font-size: 14px;
    background: var(--fundo); color: var(--texto);
    display: flex; flex-direction: column; overflow: hidden;
    user-select: none;
  }
  /* ---------- menu ---------- */
  #menu {
    display: flex; gap: 2px; padding: 4px 8px; background: var(--painel);
    border-bottom: 1px solid var(--borda); position: relative; z-index: 40;
  }
  .menu-item { position: relative; }
  .menu-botao {
    border: 0; background: transparent; padding: 5px 12px; border-radius: 6px;
    font-size: 13.5px; cursor: pointer; color: var(--texto);
  }
  .menu-botao:hover { background: var(--selecao); }
  .menu-lista {
    display: none; position: absolute; top: 100%; left: 0; min-width: 260px;
    background: var(--painel); border: 1px solid var(--borda); border-radius: 10px;
    box-shadow: 0 12px 32px rgba(15,23,42,.18); padding: 6px; z-index: 50;
  }
  .menu-lista.aberta { display: block; }
  .menu-lista button {
    display: flex; width: 100%; text-align: left; border: 0; background: transparent;
    padding: 8px 10px; border-radius: 6px; cursor: pointer; font-size: 13.5px;
    color: var(--texto); align-items: center; gap: 8px;
  }
  .menu-lista button:hover { background: var(--selecao); }
  .menu-lista button:disabled { color: #a8b3c4; cursor: default; background: transparent; }
  .menu-lista .atalho { margin-left: auto; color: var(--suave); font-size: 12px; }
  .menu-sep { height: 1px; background: var(--borda); margin: 5px 4px; }
  /* ---------- barra de ferramentas ---------- */
  #ferramentas {
    display: flex; gap: 6px; padding: 10px 12px 8px; background: var(--painel);
    border-bottom: 1px solid var(--borda); align-items: stretch; flex-wrap: wrap;
  }
  .ferramenta {
    display: flex; flex-direction: column; align-items: center; gap: 4px;
    border: 1px solid transparent; background: transparent; border-radius: 10px;
    padding: 8px 14px 6px; cursor: pointer; font-size: 12.5px; color: var(--texto);
    min-width: 86px;
  }
  .ferramenta svg { width: 26px; height: 26px; }
  .ferramenta:hover:not(:disabled) { background: #f1f5fb; border-color: var(--borda); }
  .ferramenta:disabled { opacity: .38; cursor: default; }
  .ferramenta.destaque { background: var(--azul); color: #fff; }
  .ferramenta.destaque:hover:not(:disabled) { background: var(--azul-escuro); }
  #busca-caixa { margin-left: auto; align-self: center; }
  #busca {
    border: 1px solid var(--borda); border-radius: 8px; padding: 8px 12px;
    font-size: 13.5px; width: 230px; outline: none; background: #f8fafc;
  }
  #busca:focus { border-color: var(--azul); background: #fff; }
  /* ---------- endereço ---------- */
  #endereco {
    display: flex; align-items: center; gap: 8px; padding: 7px 12px;
    background: #f8fafc; border-bottom: 1px solid var(--borda);
    font-size: 13px; color: var(--suave); white-space: nowrap; overflow: hidden;
  }
  #endereco .arquivo-nome { color: var(--texto); font-weight: 600; }
  .migalha { cursor: pointer; color: var(--azul); }
  .migalha:hover { text-decoration: underline; }
  .selo {
    background: #e0e7ff; color: var(--azul-escuro); border-radius: 999px;
    padding: 1px 9px; font-size: 11.5px; font-weight: 700;
  }
  .selo.senha { background: #fef3c7; color: #92400e; }
  /* ---------- conteúdo ---------- */
  #conteudo { flex: 1; overflow: auto; background: var(--painel); position: relative; }
  table { width: 100%; border-collapse: collapse; font-size: 13.5px; }
  thead th {
    position: sticky; top: 0; background: #f1f5f9; text-align: left;
    padding: 8px 12px; border-bottom: 1px solid var(--borda);
    font-weight: 600; color: #475569; cursor: pointer; white-space: nowrap; z-index: 2;
  }
  thead th .seta { color: var(--azul); font-size: 11px; }
  tbody td { padding: 6px 12px; border-bottom: 1px solid #eef2f7; white-space: nowrap; }
  tbody tr { cursor: default; }
  tbody tr:hover { background: #f8fafc; }
  tbody tr.selecionado { background: var(--selecao); }
  td.num, th.num { text-align: right; font-variant-numeric: tabular-nums; }
  .nome-celula { display: flex; align-items: center; gap: 9px; }
  .nome-celula svg { width: 19px; height: 19px; flex: none; }
  .cadeado { color: #d97706; font-size: 12px; }
  .caminho-suave { color: var(--suave); font-size: 12px; }
  /* ---------- início / criar ---------- */
  .tela { padding: 34px; max-width: 860px; margin: 0 auto; width: 100%; }
  .tela h1 { font-size: 26px; margin-bottom: 6px; }
  .tela .sub { color: var(--suave); margin-bottom: 24px; }
  .zona-soltar {
    border: 2px dashed #b6c4da; border-radius: 16px; padding: 38px 24px;
    text-align: center; background: #f8fafc; margin-bottom: 22px;
  }
  .zona-soltar.arrastando { border-color: var(--azul); background: var(--selecao); }
  .zona-soltar svg { width: 54px; height: 54px; margin-bottom: 10px; }
  .botoes { display: flex; gap: 10px; justify-content: center; flex-wrap: wrap; }
  .botao {
    border: 1px solid var(--borda); background: var(--painel); color: var(--texto);
    border-radius: 9px; padding: 10px 20px; font-size: 14px; cursor: pointer; font-weight: 600;
  }
  .botao:hover:not(:disabled) { background: #f1f5fb; }
  .botao.primario { background: var(--azul); border-color: var(--azul); color: #fff; }
  .botao.primario:hover:not(:disabled) { background: var(--azul-escuro); }
  .botao:disabled { opacity: .45; cursor: default; }
  .formatos { display: flex; gap: 7px; flex-wrap: wrap; justify-content: center; margin-top: 18px; }
  .formatos span {
    background: #e8eef7; color: #3c4d68; border-radius: 999px; padding: 3px 11px;
    font-size: 12px; font-weight: 600;
  }
  .recentes { margin-top: 26px; }
  .recentes h2 { font-size: 15px; margin-bottom: 10px; }
  .recente {
    display: flex; align-items: center; gap: 10px; width: 100%; text-align: left;
    border: 1px solid var(--borda); background: var(--painel); border-radius: 10px;
    padding: 10px 14px; margin-bottom: 7px; cursor: pointer; font-size: 13.5px;
  }
  .recente:hover { background: #f1f5fb; }
  .recente .caminho { color: var(--suave); font-size: 12px; overflow: hidden; text-overflow: ellipsis; }
  .item-criacao {
    display: flex; align-items: center; gap: 10px; border: 1px solid var(--borda);
    border-radius: 10px; padding: 10px 14px; margin-bottom: 7px; background: var(--painel);
  }
  .item-criacao .caminho { color: var(--suave); font-size: 12px; }
  .item-criacao .remover {
    margin-left: auto; border: 0; background: transparent; color: var(--vermelho);
    cursor: pointer; font-size: 17px; padding: 2px 8px; border-radius: 6px;
  }
  .item-criacao .remover:hover { background: #fee2e2; }
  /* ---------- rodapé ---------- */
  #rodape {
    display: flex; gap: 18px; padding: 7px 14px; background: #f8fafc;
    border-top: 1px solid var(--borda); font-size: 12.5px; color: var(--suave);
    white-space: nowrap; overflow: hidden;
  }
  /* ---------- avisos ---------- */
  #avisos { position: fixed; right: 16px; bottom: 44px; z-index: 80; display: flex; flex-direction: column; gap: 8px; max-width: 460px; }
  .aviso {
    background: #14532d; color: #fff; border-radius: 12px; padding: 13px 16px;
    box-shadow: 0 12px 30px rgba(15,23,42,.28); font-size: 13.5px; line-height: 1.45;
    white-space: pre-wrap; word-break: break-word;
  }
  .aviso.erro { background: #7f1d1d; }
  .aviso button {
    margin-top: 9px; border: 1px solid rgba(255,255,255,.55); background: transparent;
    color: #fff; border-radius: 7px; padding: 5px 12px; cursor: pointer; font-weight: 600;
  }
  /* ---------- modais ---------- */
  .fundo-modal {
    display: none; position: fixed; inset: 0; background: rgba(15,23,42,.45);
    z-index: 90; align-items: center; justify-content: center;
  }
  .fundo-modal.aberto { display: flex; }
  .modal {
    background: var(--painel); border-radius: 16px; width: 480px; max-width: calc(100vw - 40px);
    max-height: calc(100vh - 60px); overflow: auto; padding: 24px;
    box-shadow: 0 24px 60px rgba(15,23,42,.35);
  }
  .modal h2 { font-size: 19px; margin-bottom: 4px; }
  .modal .sub { color: var(--suave); font-size: 13px; margin-bottom: 16px; line-height: 1.5; }
  .campo { margin-bottom: 14px; }
  .campo label { display: block; font-weight: 600; font-size: 13px; margin-bottom: 6px; }
  .campo input[type=text], .campo input[type=password], .campo input[type=number], .campo select, .campo textarea {
    width: 100%; border: 1px solid var(--borda); border-radius: 8px; padding: 9px 11px;
    font-size: 14px; outline: none; font-family: inherit; background: #fff; color: var(--texto);
  }
  .campo input:focus, .campo select:focus, .campo textarea:focus { border-color: var(--azul); }
  .opcoes-formato { display: flex; gap: 8px; }
  .opcoes-formato label {
    flex: 1; border: 1.5px solid var(--borda); border-radius: 10px; padding: 10px;
    text-align: center; cursor: pointer; font-weight: 700; margin: 0;
  }
  .opcoes-formato label small { display: block; font-weight: 400; color: var(--suave); margin-top: 3px; font-size: 11.5px; }
  .opcoes-formato input { display: none; }
  .opcoes-formato label.marcado { border-color: var(--azul); background: var(--selecao); color: var(--azul-escuro); }
  .linha-check { display: flex; align-items: center; gap: 8px; font-size: 13.5px; margin-bottom: 12px; cursor: pointer; }
  .modal-botoes { display: flex; gap: 10px; justify-content: flex-end; margin-top: 20px; }
  .info-linha { display: flex; justify-content: space-between; padding: 7px 0; border-bottom: 1px solid #eef2f7; font-size: 13.5px; gap: 20px; }
  .info-linha b { text-align: right; word-break: break-all; }
  .sobre-texto { font-size: 13.5px; line-height: 1.6; color: #334155; }
  .sobre-texto p { margin-bottom: 10px; }
  /* ---------- progresso (diálogo estilo WinRAR) ---------- */
  #progresso-fundo {
    display: none; position: fixed; inset: 0; z-index: 95;
    background: rgba(15,23,42,.45); align-items: center; justify-content: center;
  }
  #progresso-fundo.aberto { display: flex; }
  .progresso-caixa {
    background: #f0f0f0; color: #111; border: 1px solid #a0a0a0;
    border-radius: 6px; width: min(520px, 94vw);
    box-shadow: 0 18px 50px rgba(15,23,42,.45); overflow: hidden;
    font-size: 13px;
  }
  .prog-barra-titulo {
    background: #fff; padding: 8px 12px; font-weight: 600;
    border-bottom: 1px solid #d4d4d4; display: flex; gap: 8px; align-items: center;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis;
  }
  .prog-corpo { padding: 14px 16px 12px; }
  .prog-linha { display: flex; justify-content: space-between; gap: 12px; align-items: baseline; }
  #prog-item { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .prog-pct { font-variant-numeric: tabular-nums; }
  .prog-trilho {
    height: 16px; background: #e6e6e6; border: 1px solid #bcbcbc;
    margin: 6px 0 12px; overflow: hidden;
  }
  .prog-barra { height: 100%; width: 0%; background: #06b025; transition: width .15s linear; }
  .prog-tempos { margin: 4px 0 12px; }
  .prog-tempos .prog-linha { padding: 2px 0; }
  .prog-tempo { font-variant-numeric: tabular-nums; }
  .prog-botoes { display: grid; grid-template-columns: 1fr 1fr; gap: 8px; margin-top: 4px; }
  .prog-botoes-3 { display: grid; grid-template-columns: 1fr 1fr 1fr; gap: 8px; margin-top: 8px; }
  .prog-botao {
    background: #fdfdfd; border: 1px solid #adadad; border-radius: 3px;
    padding: 6px 10px; font-size: 13px; color: #111; cursor: pointer;
  }
  .prog-botao:hover { background: #e5f1fb; border-color: #0078d7; }
  #prog-metodo-menu {
    display: none; border: 1px solid #adadad; background: #fff;
    margin-top: 8px; padding: 8px 10px;
  }
  #prog-metodo-menu.aberto { display: block; }
  #prog-metodo-menu label { display: block; padding: 3px 0; cursor: pointer; }
</style>
</head>
<body>
  <div id="menu"></div>
  <div id="ferramentas"></div>
  <div id="endereco"></div>
  <div id="conteudo"></div>
  <div id="rodape"></div>
  <div id="avisos"></div>

  <div class="fundo-modal" id="modal-criar">
    <div class="modal">
      <h2>Compactar</h2>
      <div class="sub" id="criar-resumo"></div>
      <div class="campo">
        <label>Formato</label>
        <div class="opcoes-formato" id="criar-formato">
          <label data-formato="zip">ZIP<small>abre em qualquer lugar<br>senha AES-256</small></label>
          <label data-formato="7z">7Z<small>menor tamanho<br>senha AES-256</small></label>
          <label data-formato="rar">RAR<small>formato WinRAR<br>senha + nomes ocultos</small></label>
          <label data-formato="tar.gz">TAR.GZ<small>padrão Linux<br>sem senha</small></label>
        </div>
      </div>
      <div class="campo">
        <label>Nível de compressão</label>
        <select id="criar-nivel">
          <option value="0">Armazenar (sem comprimir, mais rápido)</option>
          <option value="1">Rápido</option>
          <option value="6">Normal</option>
          <option value="9">Máximo (menor arquivo, mais lento)</option>
        </select>
      </div>
      <div class="campo" id="criar-senha-campo">
        <label>Senha (opcional)</label>
        <input type="password" id="criar-senha" placeholder="Deixe vazio para não proteger">
      </div>
      <div class="campo" id="criar-senha2-campo">
        <label>Confirmar senha</label>
        <input type="password" id="criar-senha2" placeholder="Repita a senha">
      </div>
      <label class="linha-check" id="criar-mostrar-linha">
        <input type="checkbox" id="criar-mostrar"> Mostrar senha
      </label>
      <div class="campo">
        <label>Dividir em partes</label>
        <select id="criar-dividir">
          <option value="0">Não dividir</option>
          <option value="10">Partes de 10 MB</option>
          <option value="100">Partes de 100 MB</option>
          <option value="700">Partes de 700 MB (CD)</option>
          <option value="1024">Partes de 1 GB</option>
          <option value="2048">Partes de 2 GB</option>
        </select>
      </div>
      <div class="campo" id="criar-comentario-campo">
        <label>Comentário (opcional, só ZIP)</label>
        <input type="text" id="criar-comentario" placeholder="Ex.: backup da loja, dezembro">
      </div>
      <div class="modal-botoes">
        <button class="botao" onclick="fecharModal('modal-criar')">Cancelar</button>
        <button class="botao primario" onclick="confirmarCriar()">Escolher onde salvar…</button>
      </div>
    </div>
  </div>

  <div class="fundo-modal" id="modal-extrair">
    <div class="modal">
      <h2>Extrair</h2>
      <div class="sub" id="extrair-resumo"></div>
      <div class="campo">
        <label>Para onde</label>
        <select id="extrair-destino">
          <option value="dialogo">Escolher a pasta…</option>
          <option value="pasta_nome">Pasta com o nome do arquivo, ao lado dele</option>
          <option value="aqui">Na mesma pasta do arquivo</option>
        </select>
      </div>
      <div class="campo">
        <label>Se o arquivo já existir</label>
        <select id="extrair-politica">
          <option value="renomear">Renomear o novo (nome (1), nome (2)…)</option>
          <option value="substituir">Substituir</option>
          <option value="pular">Pular</option>
        </select>
      </div>
      <label class="linha-check">
        <input type="checkbox" id="extrair-so-selecionados"> Extrair só os selecionados
      </label>
      <div class="modal-botoes">
        <button class="botao" onclick="fecharModal('modal-extrair')">Cancelar</button>
        <button class="botao primario" onclick="confirmarExtrair()">Extrair</button>
      </div>
    </div>
  </div>

  <div class="fundo-modal" id="modal-senha">
    <div class="modal">
      <h2>Arquivo protegido</h2>
      <div class="sub" id="senha-sub">Este arquivo pede senha.</div>
      <div class="campo">
        <label>Senha</label>
        <input type="password" id="senha-valor" placeholder="Digite a senha do arquivo">
      </div>
      <label class="linha-check">
        <input type="checkbox" id="senha-mostrar"> Mostrar senha
      </label>
      <div class="modal-botoes">
        <button class="botao" onclick="cancelarSenha()">Cancelar</button>
        <button class="botao primario" onclick="confirmarSenha()">Continuar</button>
      </div>
    </div>
  </div>

  <div class="fundo-modal" id="modal-info">
    <div class="modal">
      <h2>Informações</h2>
      <div class="sub">Detalhes do arquivo aberto.</div>
      <div id="info-corpo"></div>
      <div class="modal-botoes">
        <button class="botao primario" onclick="fecharModal('modal-info')">Fechar</button>
      </div>
    </div>
  </div>

  <div class="fundo-modal" id="modal-sobre">
    <div class="modal">
      <h2>Muse Compactador <span id="sobre-versao"></span></h2>
      <div class="sub">Edição Leandro — 100% em Rust, um único .exe.</div>
      <div class="sobre-texto">
        <p>Recriação original inspirada no WinRAR: nenhum código da RARLAB.
        <b>Abre e extrai</b> ZIP, 7Z, RAR (1.3 ao 7, inclusive com senha e
        multivolume), ISO (UDF e ISO9660), TAR, TAR.GZ, TAR.XZ, GZ e XZ.
        <b>Cria</b> ZIP, 7Z, RAR e TAR.GZ, com senha no ZIP, 7Z e RAR
        (no RAR e no 7Z, nem os nomes aparecem sem a senha), comentário,
        divisão em partes/volumes e teste de integridade.</p>
        <p>Limite honesto desta versão: adicionar/remover itens de um
        arquivo já criado fica para a próxima versão.</p>
        <p id="sobre-associacao"></p>
        <p id="sobre-atualizacao"></p>
      </div>
      <div class="modal-botoes" style="justify-content:space-between">
        <button class="botao" id="botao-associar" onclick="alternarAssociacao()"></button>
        <button class="botao" id="botao-atualizar" onclick="enviar({cmd:'verificar_atualizacao'})">Verificar atualizações</button>
        <button class="botao primario" onclick="fecharModal('modal-sobre')">Fechar</button>
      </div>
    </div>
  </div>

  <div class="fundo-modal" id="modal-dividir">
    <div class="modal">
      <h2>Dividir arquivo</h2>
      <div class="sub">Corta um arquivo qualquer em partes .001, .002… ao lado dele.
      Para remontar, use Ferramentas → Juntar partes.</div>
      <div class="campo">
        <label>Tamanho de cada parte (MB)</label>
        <input type="number" id="dividir-mb" value="100" min="1">
      </div>
      <div class="modal-botoes">
        <button class="botao" onclick="fecharModal('modal-dividir')">Cancelar</button>
        <button class="botao primario" onclick="confirmarDividir()">Escolher o arquivo…</button>
      </div>
    </div>
  </div>


  <div id="progresso-fundo">
    <div class="progresso-caixa">
      <div class="prog-barra-titulo"><span id="prog-titulo">Trabalhando…</span></div>
      <div class="prog-corpo">
        <div class="prog-linha">
          <span id="prog-item"></span><span class="prog-pct" id="prog-item-pct"></span>
        </div>
        <div class="prog-trilho"><div class="prog-barra" id="prog-item-barra"></div></div>
        <div class="prog-tempos">
          <div class="prog-linha"><span>Tempo decorrido</span><span class="prog-tempo" id="prog-decorrido">00:00:00</span></div>
          <div class="prog-linha"><span>Tempo estimado</span><span class="prog-tempo" id="prog-estimado">--:--:--</span></div>
          <div class="prog-linha"><span>Velocidade</span><span class="prog-tempo" id="prog-velocidade"></span></div>
        </div>
        <div class="prog-linha">
          <span>Processado</span><span class="prog-pct" id="prog-pct"></span>
        </div>
        <div class="prog-trilho"><div class="prog-barra" id="prog-barra"></div></div>
        <div class="prog-botoes">
          <button class="prog-botao" onclick="enviar({cmd:'segundo_plano'})">Segundo Plano</button>
          <button class="prog-botao" id="prog-pausa" onclick="enviar({cmd:'pausar'})">Pausa</button>
        </div>
        <div class="prog-botoes-3">
          <button class="prog-botao" onclick="enviar({cmd:'cancelar'})">Cancelar</button>
          <button class="prog-botao" onclick="document.getElementById('prog-metodo-menu').classList.toggle('aberto')">Método…</button>
          <button class="prog-botao" onclick="abrirSobre()">Ajuda</button>
        </div>
        <div id="prog-metodo-menu">
          <div style="margin-bottom:4px">Método de atualização — se o arquivo já existir:</div>
          <label><input type="radio" name="metodo" value="substituir" onchange="enviar({cmd:'metodo',politica:this.value})"> Substituir</label>
          <label><input type="radio" name="metodo" value="renomear" onchange="enviar({cmd:'metodo',politica:this.value})"> Renomear automaticamente</label>
          <label><input type="radio" name="metodo" value="pular" onchange="enviar({cmd:'metodo',politica:this.value})"> Pular</label>
        </div>
      </div>
    </div>
  </div>

<script>
"use strict";
let estado = null;
let pastaAtual = "";
let selecionados = new Set();
let ultimoClique = null;
let ordenacao = { coluna: "nome", crescente: true };
let busca = "";
let formatoCriar = "zip";
let avisoTimer = null;

const ICONES = {
  caixa: '<svg viewBox="0 0 24 24" fill="none" stroke="#b45309" stroke-width="1.8"><path d="M21 8v13H3V8"/><path d="M1 3h22v5H1z"/><path d="M10 12h4"/></svg>',
  caixaAzul: '<svg viewBox="0 0 24 24" fill="none" stroke="#2563eb" stroke-width="1.8"><path d="M21 8v13H3V8"/><path d="M1 3h22v5H1z"/><path d="M10 12h4"/></svg>',
  extrair: '<svg viewBox="0 0 24 24" fill="none" stroke="#16a34a" stroke-width="1.8"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="M7 10l5 5 5-5"/><path d="M12 15V3"/></svg>',
  adicionar: '<svg viewBox="0 0 24 24" fill="none" stroke="#2563eb" stroke-width="1.8"><circle cx="12" cy="12" r="10"/><path d="M12 8v8M8 12h8"/></svg>',
  testar: '<svg viewBox="0 0 24 24" fill="none" stroke="#0891b2" stroke-width="1.8"><path d="M22 11.1V12a10 10 0 1 1-5.9-9.1"/><path d="M22 4L12 14l-3-3"/></svg>',
  info: '<svg viewBox="0 0 24 24" fill="none" stroke="#64748b" stroke-width="1.8"><circle cx="12" cy="12" r="10"/><path d="M12 16v-4M12 8h.01"/></svg>',
  pasta: '<svg viewBox="0 0 24 24" fill="#fbbf24" stroke="#d97706" stroke-width="1.4"><path d="M22 19a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2h5l2 3h9a2 2 0 0 1 2 2z"/></svg>',
  arquivo: '<svg viewBox="0 0 24 24" fill="#f1f5f9" stroke="#94a3b8" stroke-width="1.4"><path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/></svg>',
  voltar: '<svg viewBox="0 0 24 24" fill="none" stroke="#64748b" stroke-width="1.8"><path d="M19 12H5"/><path d="M12 19l-7-7 7-7"/></svg>',
};

function enviar(comando) {
  window.ipc.postMessage(JSON.stringify(comando));
}
function esc(texto) {
  return String(texto ?? "").replace(/[&<>"']/g, c => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
}

window.__estado = function(novo) {
  const arquivoAnterior = estado && estado.arquivo ? estado.arquivo.caminho : null;
  estado = novo;
  const arquivoAtual = estado.arquivo ? estado.arquivo.caminho : null;
  if (arquivoAnterior !== arquivoAtual) {
    pastaAtual = ""; selecionados.clear(); busca = "";
    const campo = document.getElementById("busca");
    if (campo) campo.value = "";
  }
  desenhar();
  if (estado.pedir_senha) {
    document.getElementById("senha-sub").textContent = estado.senha_errada
      ? "Senha errada. Tente de novo."
      : "Este arquivo pede senha.";
    abrirModal("modal-senha");
    setTimeout(() => document.getElementById("senha-valor").focus(), 60);
  } else {
    fecharModal("modal-senha");
    document.getElementById("senha-valor").value = "";
  }
  if (estado.aviso) mostrarAviso(estado.aviso, false, estado.pasta_destino);
  if (estado.erro) mostrarAviso(estado.erro, true, null);
};

let progInicio = null;
function tamanhoTexto(bytes) {
  if (bytes >= 1073741824) return (bytes / 1073741824).toFixed(2).replace(".", ",") + " GB";
  if (bytes >= 1048576) return (bytes / 1048576).toFixed(1).replace(".", ",") + " MB";
  if (bytes >= 1024) return (bytes / 1024).toFixed(1).replace(".", ",") + " KB";
  return bytes + " B";
}
function tempoTexto(segundos) {
  segundos = Math.max(0, Math.round(segundos));
  const h = Math.floor(segundos / 3600);
  const m = Math.floor((segundos % 3600) / 60);
  const s = segundos % 60;
  const dois = n => String(n).padStart(2, "0");
  return dois(h) + ":" + dois(m) + ":" + dois(s);
}
window.__progresso = function(p) {
  const fundo = document.getElementById("progresso-fundo");
  if (!p.ativo) { fundo.classList.remove("aberto"); progInicio = null; return; }
  fundo.classList.add("aberto");
  document.getElementById("prog-titulo").textContent = p.titulo || "Trabalhando…";
  if (p.item) document.getElementById("prog-item").textContent = p.item;
  document.getElementById("prog-pausa").textContent = p.pausado ? "Continuar" : "Pausa";
  if (!progInicio || p.feitos < progInicio.feitos) {
    progInicio = { tempo: performance.now(), feitos: p.feitos, pausadoMs: 0, pausaDesde: null };
  }
  const agora = performance.now();
  if (p.pausado && !progInicio.pausaDesde) progInicio.pausaDesde = agora;
  if (!p.pausado && progInicio.pausaDesde) {
    progInicio.pausadoMs += agora - progInicio.pausaDesde;
    progInicio.pausaDesde = null;
  }
  const decorrido = (agora - progInicio.tempo - progInicio.pausadoMs -
    (progInicio.pausaDesde ? agora - progInicio.pausaDesde : 0)) / 1000;
  document.getElementById("prog-decorrido").textContent = tempoTexto(decorrido);
  // Barra do arquivo atual.
  if (p.item_total > 0) {
    const pctItem = Math.min(100, Math.floor(p.item_feitos * 100 / p.item_total));
    document.getElementById("prog-item-barra").style.width = pctItem + "%";
    document.getElementById("prog-item-pct").textContent = pctItem + "%";
  } else {
    document.getElementById("prog-item-barra").style.width = "0%";
    document.getElementById("prog-item-pct").textContent = "";
  }
  // Barra geral "Processado" + estimado + velocidade.
  if (p.total > 0) {
    const pct = Math.min(100, Math.floor(p.feitos * 100 / p.total));
    document.getElementById("prog-barra").style.width = pct + "%";
    document.getElementById("prog-pct").textContent = pct + "%";
    const avancou = p.feitos - progInicio.feitos;
    if (decorrido >= 1 && avancou > 0 && p.feitos < p.total && !p.pausado) {
      const velocidade = avancou / decorrido;
      document.getElementById("prog-estimado").textContent =
        tempoTexto((p.total - p.feitos) / velocidade);
      document.getElementById("prog-velocidade").textContent =
        tamanhoTexto(Math.round(velocidade)) + "/s";
    }
  } else {
    document.getElementById("prog-barra").style.width = "0%";
    document.getElementById("prog-pct").textContent = "";
  }
};

function mostrarAviso(texto, erro, pastaDestino) {
  const caixa = document.getElementById("avisos");
  caixa.innerHTML = "";
  const div = document.createElement("div");
  div.className = "aviso" + (erro ? " erro" : "");
  div.textContent = texto;
  if (pastaDestino) {
    const botao = document.createElement("button");
    botao.textContent = "Abrir a pasta";
    botao.onclick = () => enviar({cmd: "abrir_pasta", caminho: pastaDestino});
    div.appendChild(document.createElement("br"));
    div.appendChild(botao);
  }
  caixa.appendChild(div);
  clearTimeout(avisoTimer);
  avisoTimer = setTimeout(() => { caixa.innerHTML = ""; }, erro ? 14000 : 9000);
  div.onclick = e => { if (e.target === div) caixa.innerHTML = ""; };
}

/* ---------------- desenho geral ---------------- */
function desenhar() {
  desenharMenu();
  desenharFerramentas();
  desenharEndereco();
  desenharConteudo();
  desenharRodape();
}

function desenharMenu() {
  const temArquivo = !!estado.arquivo;
  const temItens = estado.itens_criacao.length > 0;
  document.getElementById("menu").innerHTML = `
    <div class="menu-item">
      <button class="menu-botao" onclick="alternarMenu(this)">Arquivo</button>
      <div class="menu-lista">
        <button onclick="fecharMenus();enviar({cmd:'abrir_dialogo'})">Abrir arquivo compactado…<span class="atalho">Ctrl+O</span></button>
        <button onclick="fecharMenus();enviar({cmd:'novo'})">Novo (compactar arquivos)</button>
        <button ${temArquivo ? "" : "disabled"} onclick="fecharMenus();enviar({cmd:'fechar_arquivo'})">Fechar arquivo</button>
        <div class="menu-sep"></div>
        <button onclick="fecharMenus();enviar({cmd:'sair'})">Sair</button>
      </div>
    </div>
    <div class="menu-item">
      <button class="menu-botao" onclick="alternarMenu(this)">Comandos</button>
      <div class="menu-lista">
        <button ${temItens ? "" : "disabled"} onclick="fecharMenus();abrirModalCriar()">Compactar os itens escolhidos…</button>
        <button ${temArquivo ? "" : "disabled"} onclick="fecharMenus();abrirModalExtrair()">Extrair…<span class="atalho">Ctrl+E</span></button>
        <button ${temArquivo ? "" : "disabled"} onclick="fecharMenus();extrairRapido('pasta_nome')">Extrair para pasta com o nome do arquivo</button>
        <button ${temArquivo ? "" : "disabled"} onclick="fecharMenus();extrairRapido('aqui')">Extrair aqui (mesma pasta)</button>
        <button ${temArquivo ? "" : "disabled"} onclick="fecharMenus();enviar({cmd:'testar'})">Testar integridade</button>
        <button ${temArquivo ? "" : "disabled"} onclick="fecharMenus();abrirInfo()">Informações do arquivo</button>
      </div>
    </div>
    <div class="menu-item">
      <button class="menu-botao" onclick="alternarMenu(this)">Ferramentas</button>
      <div class="menu-lista">
        <button onclick="fecharMenus();enviar({cmd:'juntar_dialogo'})">Juntar partes (.001, .002…)</button>
        <button onclick="fecharMenus();abrirModal('modal-dividir')">Dividir um arquivo em partes…</button>
        <div class="menu-sep"></div>
        <button onclick="fecharMenus();alternarAssociacao()">${estado.associacao_ativa ? "Desativar integração com o Windows" : "Integrar ao Windows (menu de contexto)"}</button>
        <button onclick="fecharMenus();enviar({cmd:'limpar_recentes'})">Limpar recentes</button>
      </div>
    </div>
    <div class="menu-item">
      <button class="menu-botao" onclick="alternarMenu(this)">Ajuda</button>
      <div class="menu-lista">
        <button onclick="fecharMenus();enviar({cmd:'verificar_atualizacao'})">Verificar atualizações</button>
        ${estado.atualizacao_pronta ? `<button onclick="fecharMenus();enviar({cmd:'aplicar_atualizacao'})">Reiniciar para atualizar (${estado.atualizacao_pronta})</button>` : ""}
        <button onclick="fecharMenus();abrirSobre()">Sobre o Muse Compactador</button>
      </div>
    </div>`;
}
function alternarMenu(botao) {
  const lista = botao.nextElementSibling;
  const estava = lista.classList.contains("aberta");
  fecharMenus();
  if (!estava) lista.classList.add("aberta");
}
function fecharMenus() {
  document.querySelectorAll(".menu-lista").forEach(l => l.classList.remove("aberta"));
}
document.addEventListener("click", e => {
  if (!e.target.closest(".menu-item")) fecharMenus();
});

function desenharFerramentas() {
  const temArquivo = !!estado.arquivo;
  const temItens = estado.itens_criacao.length > 0;
  const ocupado = estado.ocupado;
  document.getElementById("ferramentas").innerHTML = `
    <button class="ferramenta" ${ocupado ? "disabled" : ""} onclick="enviar({cmd:'abrir_dialogo'})">${ICONES.caixaAzul}Abrir</button>
    <button class="ferramenta" ${ocupado ? "disabled" : ""} onclick="enviar({cmd:'adicionar_dialogo', pasta:false})">${ICONES.adicionar}Adicionar</button>
    <button class="ferramenta destaque" ${temItens && !ocupado ? "" : "disabled"} onclick="abrirModalCriar()">${ICONES.caixa}Compactar</button>
    <button class="ferramenta" ${temArquivo && !ocupado ? "" : "disabled"} onclick="abrirModalExtrair()">${ICONES.extrair}Extrair para</button>
    <button class="ferramenta" ${temArquivo && !ocupado ? "" : "disabled"} onclick="extrairRapido('pasta_nome')">${ICONES.extrair}Extrair aqui</button>
    <button class="ferramenta" ${temArquivo && !ocupado ? "" : "disabled"} onclick="enviar({cmd:'testar'})">${ICONES.testar}Testar</button>
    <button class="ferramenta" ${temArquivo ? "" : "disabled"} onclick="abrirInfo()">${ICONES.info}Info</button>
    <div id="busca-caixa">
      <input id="busca" type="text" placeholder="Buscar dentro do arquivo…" value="${esc(busca)}"
        ${temArquivo ? "" : "disabled"} oninput="busca=this.value;desenharConteudo()">
    </div>`;
}

function desenharEndereco() {
  const caixa = document.getElementById("endereco");
  if (estado.modo === "criar") {
    caixa.innerHTML = `<span class="arquivo-nome">Novo arquivo compactado</span>
      <span>— escolha os arquivos e clique em Compactar</span>`;
    return;
  }
  if (!estado.arquivo) {
    caixa.innerHTML = `<span>Nenhum arquivo aberto</span>`;
    return;
  }
  const a = estado.arquivo;
  let migalhas = `<span class="migalha" onclick="irParaPasta('')">${esc(a.nome)}</span>`;
  if (pastaAtual) {
    const partes = pastaAtual.split("/");
    let acumulado = "";
    for (const parte of partes) {
      acumulado = acumulado ? acumulado + "/" + parte : parte;
      const destino = acumulado;
      migalhas += ` <span>›</span> <span class="migalha" onclick="irParaPasta('${esc(destino)}')">${esc(parte)}</span>`;
    }
  }
  caixa.innerHTML = `
    <span class="selo">${esc(a.formato)}</span>
    ${a.tem_senha ? '<span class="selo senha">com senha</span>' : ""}
    ${migalhas}
    <span style="margin-left:auto" title="${esc(a.caminho)}">${esc(a.caminho)}</span>`;
}

function desenharRodape() {
  const caixa = document.getElementById("rodape");
  if (estado.arquivo && estado.modo === "arquivo") {
    const a = estado.arquivo;
    const sel = selecionados.size;
    caixa.innerHTML = `
      <span>${a.total_arquivos} arquivo(s), ${a.total_pastas} pasta(s)</span>
      <span>Tamanho original: ${esc(a.tamanho_total_texto)}</span>
      <span>Compactado: ${esc(a.tamanho_texto)} (${esc(a.razao)})</span>
      ${sel ? `<span>${sel} selecionado(s)</span>` : ""}
      <span style="margin-left:auto">Muse Compactador ${esc(estado.versao)}</span>`;
  } else if (estado.modo === "criar") {
    caixa.innerHTML = `
      <span>${estado.resumo_criacao.arquivos} arquivo(s) para compactar</span>
      <span>Total: ${esc(estado.resumo_criacao.tamanho_texto)}</span>
      <span style="margin-left:auto">Muse Compactador ${esc(estado.versao)}</span>`;
  } else {
    caixa.innerHTML = `<span>Arraste um arquivo compactado para cá, ou clique em Abrir.</span>
      <span style="margin-left:auto">Muse Compactador ${esc(estado.versao)}</span>`;
  }
}

/* ---------------- conteúdo ---------------- */
function desenharConteudo() {
  const caixa = document.getElementById("conteudo");
  if (estado.modo === "criar") { desenharCriar(caixa); return; }
  if (!estado.arquivo) { desenharInicio(caixa); return; }
  desenharArquivo(caixa);
}

function desenharInicio(caixa) {
  const recentes = estado.recentes.map(r => `
    <button class="recente" onclick="enviar({cmd:'abrir', caminho:'${esc(r.caminho).replace(/'/g, "\\'")}'})">
      ${ICONES.caixa}
      <span><b>${esc(r.nome)}</b><br><span class="caminho">${esc(r.caminho)}</span></span>
    </button>`).join("");
  caixa.innerHTML = `
    <div class="tela">
      <h1>Muse Compactador</h1>
      <div class="sub">Compacta e extrai arquivos, estilo WinRAR — 100% em Rust.</div>
      <div class="zona-soltar" id="zona-soltar">
        <img src="data:image/png;base64,__ICONE_BASE64__" alt="" style="width:92px;height:92px;margin-bottom:10px">
        <div style="font-size:16px;font-weight:600;margin-bottom:4px">Arraste arquivos para cá</div>
        <div style="color:var(--suave);margin-bottom:18px">Um arquivo compactado abre na hora. Arquivos comuns viram um novo compactado.</div>
        <div class="botoes">
          <button class="botao primario" onclick="enviar({cmd:'abrir_dialogo'})">Abrir arquivo compactado</button>
          <button class="botao" onclick="enviar({cmd:'adicionar_dialogo', pasta:false})">Compactar arquivos</button>
          <button class="botao" onclick="enviar({cmd:'adicionar_dialogo', pasta:true})">Compactar uma pasta</button>
        </div>
        <div class="formatos">
          <span>Abre: ZIP</span><span>7Z</span><span>RAR</span><span>ISO</span><span>TAR</span><span>TAR.GZ</span><span>TAR.XZ</span><span>GZ</span><span>XZ</span>
          <span>Cria: ZIP</span><span>7Z</span><span>RAR</span><span>TAR.GZ</span><span>Senha AES-256</span>
        </div>
      </div>
      ${estado.recentes.length ? `<div class="recentes"><h2>Recentes</h2>${recentes}</div>` : ""}
    </div>`;
}

function desenharCriar(caixa) {
  const itens = estado.itens_criacao.map(i => `
    <div class="item-criacao">
      ${i.pasta ? ICONES.pasta : ICONES.arquivo}
      <span><b>${esc(i.nome)}</b> <span style="color:var(--suave)">(${esc(i.tamanho_texto)})</span><br>
      <span class="caminho">${esc(i.caminho)}</span></span>
      <button class="remover" title="Remover" onclick="enviar({cmd:'remover_item', caminho:'${esc(i.caminho).replace(/'/g, "\\'")}'})">✕</button>
    </div>`).join("");
  caixa.innerHTML = `
    <div class="tela">
      <h1>Novo arquivo compactado</h1>
      <div class="sub">${estado.resumo_criacao.arquivos} arquivo(s), ${esc(estado.resumo_criacao.tamanho_texto)} no total.
      Arraste mais arquivos para cá se quiser.</div>
      ${itens || '<div class="zona-soltar"><div style="font-weight:600">Nenhum item ainda</div><div style="color:var(--suave)">Arraste arquivos ou use os botões abaixo.</div></div>'}
      <div class="botoes" style="justify-content:flex-start;margin-top:18px">
        <button class="botao" onclick="enviar({cmd:'adicionar_dialogo', pasta:false})">Adicionar arquivos…</button>
        <button class="botao" onclick="enviar({cmd:'adicionar_dialogo', pasta:true})">Adicionar pasta…</button>
        <button class="botao primario" ${estado.itens_criacao.length ? "" : "disabled"} onclick="abrirModalCriar()">Compactar…</button>
        <button class="botao" onclick="enviar({cmd:'limpar_criacao'})">Limpar</button>
      </div>
    </div>`;
}

/* Filhos da pasta atual, sintetizando pastas que só existem no caminho. */
function filhosDaPasta() {
  const prefixo = pastaAtual ? pastaAtual + "/" : "";
  const mapa = new Map();
  for (const e of estado.entradas) {
    if (!e.caminho.startsWith(prefixo)) continue;
    const resto = e.caminho.slice(prefixo.length);
    if (!resto) continue;
    const partes = resto.split("/").filter(Boolean);
    if (partes.length === 1) {
      mapa.set(e.caminho, e);
    } else {
      const caminhoPasta = prefixo + partes[0];
      if (!mapa.has(caminhoPasta)) {
        mapa.set(caminhoPasta, {
          caminho: caminhoPasta, nome: partes[0], pasta: true,
          tamanho: 0, tamanho_texto: "", compactado_texto: "", razao: "",
          modificado_texto: "", tipo: "Pasta", metodo: "", criptografado: false, link: false,
          sintetizada: true,
        });
      }
      const sint = mapa.get(caminhoPasta);
      if (sint.sintetizada && !e.pasta) sint.tamanho += e.tamanho;
    }
  }
  return [...mapa.values()];
}

function itensVisiveis() {
  let itens;
  if (busca.trim()) {
    const termo = busca.trim().toLowerCase();
    itens = estado.entradas.filter(e => e.caminho.toLowerCase().includes(termo));
  } else {
    itens = filhosDaPasta();
  }
  const dir = ordenacao.crescente ? 1 : -1;
  itens.sort((a, b) => {
    if (a.pasta !== b.pasta) return a.pasta ? -1 : 1;
    let r = 0;
    if (ordenacao.coluna === "tamanho") r = a.tamanho - b.tamanho;
    else if (ordenacao.coluna === "tipo") r = a.tipo.localeCompare(b.tipo);
    else if (ordenacao.coluna === "modificado") r = (a.modificado || 0) - (b.modificado || 0);
    else r = a.nome.toLowerCase().localeCompare(b.nome.toLowerCase());
    return r * dir;
  });
  return itens;
}

function desenharArquivo(caixa) {
  const itens = itensVisiveis();
  const seta = coluna => ordenacao.coluna === coluna
    ? ` <span class="seta">${ordenacao.crescente ? "▲" : "▼"}</span>` : "";
  let linhas = "";
  if (pastaAtual && !busca.trim()) {
    linhas += `<tr ondblclick="subirPasta()">
      <td><span class="nome-celula">${ICONES.voltar}<b>..</b></span></td>
      <td class="num"></td><td class="num"></td><td class="num"></td><td></td><td>Pasta</td></tr>`;
  }
  for (const e of itens) {
    const sel = selecionados.has(e.caminho) ? "selecionado" : "";
    const nomeMostrar = busca.trim()
      ? `${esc(e.nome)} <span class="caminho-suave">${esc(e.caminho)}</span>`
      : esc(e.nome);
    linhas += `<tr class="${sel}" data-caminho="${esc(e.caminho)}"
        onclick="clicarItem(event, '${esc(e.caminho).replace(/'/g, "\\'")}')"
        ondblclick="abrirItem('${esc(e.caminho).replace(/'/g, "\\'")}', ${e.pasta})">
      <td><span class="nome-celula">${e.pasta ? ICONES.pasta : ICONES.arquivo}<span>${nomeMostrar}</span>
        ${e.criptografado ? '<span class="cadeado" title="Protegido por senha">🔒</span>' : ""}</span></td>
      <td class="num">${e.pasta && e.sintetizada ? "" : esc(e.tamanho_texto)}</td>
      <td class="num">${esc(e.compactado_texto)}</td>
      <td class="num">${esc(e.razao)}</td>
      <td>${esc(e.modificado_texto)}</td>
      <td>${esc(e.tipo)}${e.metodo ? ` <span class="caminho-suave">${esc(e.metodo)}</span>` : ""}</td>
    </tr>`;
  }
  if (!itens.length) {
    linhas += `<tr><td colspan="6" style="text-align:center;color:var(--suave);padding:34px">
      ${busca.trim() ? "Nada encontrado para essa busca." : "Pasta vazia."}</td></tr>`;
  }
  caixa.innerHTML = `
    <table>
      <thead><tr>
        <th onclick="ordenarPor('nome')">Nome${seta("nome")}</th>
        <th class="num" onclick="ordenarPor('tamanho')">Tamanho${seta("tamanho")}</th>
        <th class="num">Compactado</th>
        <th class="num">Razão</th>
        <th onclick="ordenarPor('modificado')">Modificado${seta("modificado")}</th>
        <th onclick="ordenarPor('tipo')">Tipo${seta("tipo")}</th>
      </tr></thead>
      <tbody>${linhas}</tbody>
    </table>`;
}

function ordenarPor(coluna) {
  if (ordenacao.coluna === coluna) ordenacao.crescente = !ordenacao.crescente;
  else ordenacao = { coluna, crescente: true };
  desenharConteudo();
}
function irParaPasta(pasta) {
  pastaAtual = pasta; selecionados.clear();
  desenharEndereco(); desenharConteudo(); desenharRodape();
}
function subirPasta() {
  const partes = pastaAtual.split("/").filter(Boolean);
  partes.pop();
  irParaPasta(partes.join("/"));
}
function clicarItem(evento, caminho) {
  const itens = itensVisiveis().map(i => i.caminho);
  if (evento.shiftKey && ultimoClique) {
    const a = itens.indexOf(ultimoClique), b = itens.indexOf(caminho);
    if (a >= 0 && b >= 0) {
      selecionados.clear();
      for (let i = Math.min(a, b); i <= Math.max(a, b); i++) selecionados.add(itens[i]);
    }
  } else if (evento.ctrlKey || evento.metaKey) {
    selecionados.has(caminho) ? selecionados.delete(caminho) : selecionados.add(caminho);
    ultimoClique = caminho;
  } else {
    selecionados.clear();
    selecionados.add(caminho);
    ultimoClique = caminho;
  }
  desenharConteudo(); desenharRodape();
}
function abrirItem(caminho, pasta) {
  if (pasta) { irParaPasta(caminho.replace(/\/$/, "")); return; }
  enviar({cmd: "abrir_item", item: caminho});
}

/* ---------------- modais ---------------- */
function abrirModal(id) { document.getElementById(id).classList.add("aberto"); }
function fecharModal(id) { document.getElementById(id).classList.remove("aberto"); }
document.querySelectorAll(".fundo-modal").forEach(fundo => {
  fundo.addEventListener("click", e => { if (e.target === fundo && fundo.id !== "modal-senha") fecharModal(fundo.id); });
});

function abrirModalCriar() {
  formatoCriar = estado.dados.formato || "zip";
  document.querySelectorAll("#criar-formato label").forEach(rotulo => {
    rotulo.classList.toggle("marcado", rotulo.dataset.formato === formatoCriar);
    rotulo.onclick = () => {
      formatoCriar = rotulo.dataset.formato;
      document.querySelectorAll("#criar-formato label").forEach(r =>
        r.classList.toggle("marcado", r.dataset.formato === formatoCriar));
      atualizarCamposCriar();
    };
  });
  document.getElementById("criar-nivel").value = String(estado.dados.nivel ?? 6);
  document.getElementById("criar-senha").value = "";
  document.getElementById("criar-senha2").value = "";
  document.getElementById("criar-comentario").value = "";
  document.getElementById("criar-resumo").textContent =
    `${estado.resumo_criacao.arquivos} arquivo(s), ${estado.resumo_criacao.tamanho_texto} no total.`;
  atualizarCamposCriar();
  abrirModal("modal-criar");
}
function atualizarCamposCriar() {
  const semSenha = formatoCriar === "tar.gz";
  document.getElementById("criar-senha-campo").style.display = semSenha ? "none" : "";
  document.getElementById("criar-senha2-campo").style.display = semSenha ? "none" : "";
  document.getElementById("criar-mostrar-linha").style.display = semSenha ? "none" : "";
  document.getElementById("criar-comentario-campo").style.display =
    (formatoCriar === "zip" || formatoCriar === "rar") ? "" : "none";
}
document.getElementById("criar-mostrar").addEventListener("change", e => {
  const tipo = e.target.checked ? "text" : "password";
  document.getElementById("criar-senha").type = tipo;
  document.getElementById("criar-senha2").type = tipo;
});
function confirmarCriar() {
  const senha = document.getElementById("criar-senha").value;
  const senha2 = document.getElementById("criar-senha2").value;
  if (formatoCriar !== "tar.gz" && senha && senha !== senha2) {
    mostrarAviso("As senhas não conferem. Confira e tente de novo.", true, null);
    return;
  }
  fecharModal("modal-criar");
  enviar({
    cmd: "criar",
    formato: formatoCriar,
    nivel: parseInt(document.getElementById("criar-nivel").value, 10),
    senha: formatoCriar === "tar.gz" ? "" : senha,
    comentario: document.getElementById("criar-comentario").value,
    dividir_mb: parseInt(document.getElementById("criar-dividir").value, 10),
  });
}

function abrirModalExtrair() {
  document.getElementById("extrair-politica").value = estado.dados.politica || "renomear";
  const caixaSel = document.getElementById("extrair-so-selecionados");
  caixaSel.checked = selecionados.size > 0;
  caixaSel.disabled = selecionados.size === 0;
  document.getElementById("extrair-resumo").textContent = selecionados.size
    ? `${selecionados.size} item(ns) selecionado(s) de ${estado.arquivo.nome}.`
    : `Todos os ${estado.arquivo.total_arquivos} arquivo(s) de ${estado.arquivo.nome}.`;
  abrirModal("modal-extrair");
}
function confirmarExtrair() {
  fecharModal("modal-extrair");
  const soSelecionados = document.getElementById("extrair-so-selecionados").checked;
  enviar({
    cmd: "extrair",
    destino_tipo: document.getElementById("extrair-destino").value,
    politica: document.getElementById("extrair-politica").value,
    selecionados: soSelecionados ? [...selecionados] : null,
  });
}
function extrairRapido(tipo) {
  enviar({
    cmd: "extrair",
    destino_tipo: tipo,
    politica: estado.dados.politica || "renomear",
    selecionados: selecionados.size ? [...selecionados] : null,
  });
}

document.getElementById("senha-mostrar").addEventListener("change", e => {
  document.getElementById("senha-valor").type = e.target.checked ? "text" : "password";
});
document.getElementById("senha-valor").addEventListener("keydown", e => {
  if (e.key === "Enter") confirmarSenha();
});
function confirmarSenha() {
  enviar({cmd: "senha", senha: document.getElementById("senha-valor").value});
}
function cancelarSenha() {
  fecharModal("modal-senha");
  enviar({cmd: "senha_cancelar"});
}

function abrirInfo() {
  const a = estado.arquivo;
  if (!a) return;
  const linha = (rotulo, valor) => `<div class="info-linha"><span>${rotulo}</span><b>${esc(valor)}</b></div>`;
  document.getElementById("info-corpo").innerHTML =
    linha("Arquivo", a.nome) +
    linha("Caminho", a.caminho) +
    linha("Formato", a.formato + (a.solido ? " (sólido)" : "")) +
    (a.volumes > 1 ? linha("Volumes", a.volumes) : "") +
    linha("Arquivos", a.total_arquivos) +
    linha("Pastas", a.total_pastas) +
    linha("Tamanho original", a.tamanho_total_texto) +
    linha("Tamanho compactado", a.tamanho_texto) +
    linha("Razão de compressão", a.razao) +
    linha("Protegido por senha", a.tem_senha ? "Sim" : "Não") +
    (a.comentario ? linha("Comentário", a.comentario) : "");
  abrirModal("modal-info");
}

function abrirSobre() {
  document.getElementById("sobre-versao").textContent = estado.versao;
  document.getElementById("sobre-associacao").textContent = estado.associacao_ativa
    ? "Integração com o Windows ativada: duplo clique abre aqui e o botão direito tem \"Compactar com Muse Compactador\" e \"Extrair aqui\"."
    : "Integração com o Windows desativada. Ativando, o duplo clique em .zip/.7z/.rar abre aqui e o botão direito ganha \"Compactar\" e \"Extrair aqui\" (só para o teu usuário, sem administrador, reversível).";
  document.getElementById("botao-associar").textContent = estado.associacao_ativa
    ? "Desativar integração" : "Integrar ao Windows";
  document.getElementById("sobre-atualizacao").textContent = estado.status_atualizacao ||
    "Atualização automática via GitHub: verifica ao abrir e avisa quando houver versão nova.";
  const botaoAtualizar = document.getElementById("botao-atualizar");
  if (estado.atualizacao_pronta) {
    botaoAtualizar.textContent = "Reiniciar para atualizar (" + estado.atualizacao_pronta + ")";
    botaoAtualizar.onclick = () => enviar({cmd: "aplicar_atualizacao"});
  } else {
    botaoAtualizar.textContent = "Verificar atualizações";
    botaoAtualizar.onclick = () => enviar({cmd: "verificar_atualizacao"});
  }
  abrirModal("modal-sobre");
}
function alternarAssociacao() {
  enviar({cmd: estado.associacao_ativa ? "desassociar" : "associar"});
  fecharModal("modal-sobre");
}
function confirmarDividir() {
  fecharModal("modal-dividir");
  enviar({cmd: "dividir_dialogo", mb: parseInt(document.getElementById("dividir-mb").value, 10) || 100});
}

/* ---------------- teclado ---------------- */
document.addEventListener("keydown", e => {
  if (e.target.tagName === "INPUT" || e.target.tagName === "TEXTAREA" || e.target.tagName === "SELECT") return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") { e.preventDefault(); enviar({cmd: "abrir_dialogo"}); }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "e" && estado && estado.arquivo) { e.preventDefault(); abrirModalExtrair(); }
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a" && estado && estado.arquivo) {
    e.preventDefault();
    selecionados = new Set(itensVisiveis().map(i => i.caminho));
    desenharConteudo(); desenharRodape();
  }
  if (e.key === "Backspace" && estado && estado.arquivo && pastaAtual) { e.preventDefault(); subirPasta(); }
  if (e.key === "Escape") {
    document.querySelectorAll(".fundo-modal.aberto").forEach(m => { if (m.id !== "modal-senha") fecharModal(m.id); });
    fecharMenus();
  }
});
</script>
</body>
</html>
"##;
