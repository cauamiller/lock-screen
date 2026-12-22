# Trava PC

Bloqueia teclado, cliques, touchpad e touchscreen sem precisar de admin, de forma discreta:
nada aparece na tela e o cursor continua se mexendo normalmente — só que nada responde.
Para destravar, você repete uma **sequência secreta de atalhos comuns** (ex.: Alt+Tab, tecla
⊞ Windows, F5). Não existe caixa de senha, nada pisca: para quem olha, parece só alguém
mexendo num PC travado. O PC volta ao vivo no instante em que a sequência certa é feita.

## Uso
- Primeira execução (ou `trava-pc.exe --configurar`): monta a sequência de desbloqueio
  (mínimo 3 atalhos), feita duas vezes para confirmar. Durante a configuração a janela mostra
  os atalhos capturados (ex.: "Alt + Tab   ⊞ Win   F5"). Enter confirma, Backspace apaga o
  último, Esc cancela — por isso esses três não entram na sequência.
- Cada passo pode ser: uma tecla (letra, F5, seta, Tab…), um atalho com modificadores
  (Alt+Tab, Ctrl+Shift+Algo, ⊞+D) ou uma modificadora tocada sozinha (só a tecla ⊞ Windows, só Alt).
- Depois disso, abrir o `trava-pc.exe` = bloquear. Dica: fixe na barra de tarefas; se ficar
  na posição 1, `Win+1` bloqueia.
- Destravar: com o PC travado, repita a sequência de atalhos. Não precisa clicar em nada nem
  abrir janela. Erros não dão aviso: pode errar e continuar que a janela deslizante pega a
  sequência certa assim que ela aparece.
- `trava-pc.exe --teste 15`: bloqueia e se solta sozinho em 15s (pra experimentar sem medo).

## Parece vivo, mas ninguém faz nada
Com o PC travado, continuam funcionando normalmente os atalhos de **navegação e mídia** — Alt+Tab, a tecla
**⊞ Windows** (e combos de Win cuja outra tecla não seja letra), **Tab**, e **volume/mídia**. O brilho da tela
costuma ser tratado pelo hardware, então também responde. Assim o PC parece um PC normal, não um congelado.
Ao mesmo tempo, **tudo que digita texto (letras, números, Enter, espaço, F1–F12…) e todos os cliques do mouse
continuam bloqueados**. Ou seja: dá pra alguém dar Alt+Tab até o Teams, mas não consegue escrever uma mensagem
nem clicar em "Enviar". A lista de teclas liberadas é fixa no código (`locked_pass` em `src/hook.rs`).

## Proteções
- Hooks de baixo nível (WH_KEYBOARD_LL / WH_MOUSE_LL) engolem teclado e cliques, menos os atalhos de
  navegação/mídia da lista acima. Só o movimento do cursor e esses atalhos passam.
- Em PC com touchscreen, uma camada invisível por cima de todos os monitores absorve o toque (gestos de borda
  desligados); sem touchscreen ela deixa o mouse atravessar, então cursor e hover funcionam normalmente.
- Processo sem permissão de encerramento para o usuário: Gerenciador de Tarefas sem admin dá "Acesso negado".
- Ctrl+Alt+Del ou troca de área de trabalho virtual → o Windows é bloqueado na hora (Win+L).
- Ao desbloquear o Windows com a senha dele, o Trava PC também se fecha (é a saída de emergência
  se esquecer a sequência).
- A sequência nunca é gravada: no `config.ini` ficam só o número de atalhos e um hash PBKDF2-SHA256
  (300k iterações) de uma forma canônica da sequência, em `%APPDATA%\TravaPC\config.ini`.
- A tela não apaga/entra em suspensão enquanto bloqueado.

## Config (`%APPDATA%\TravaPC\config.ini`)
`opacidade` (0–255, escurecimento; padrão 1 = praticamente invisível), `mensagem`
(vazio = modo discreto, nada na tela; com texto mostra um aviso no topo).

Dica: renomeie o exe para algo sem graça (ex.: `RuntimeBroker64.exe`) se quiser que nem o nome entregue.

## Build
Exe pronto: `trava-pc.exe` na raiz do repositório (ou na página de Releases).

`cargo build --release` → `target/release/trava-pc.exe` (~220 KB, sem dependências).
