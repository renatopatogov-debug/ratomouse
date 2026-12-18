# Handoff — Projeto Megazord (para outro assistente de IA)

Leia este documento inteiro antes de mexer em qualquer coisa. Ele resume o projeto, as decisões já tomadas, o estado atual e como trabalhar com o usuário.

## 1. O que é
Um app para compartilhar **um mouse e um teclado entre 3 dispositivos: 2 PCs Windows + 1 celular Android (Samsung)**, passando o cursor pela borda da tela. É um clone aberto do **ShareMouse / Input Director**, que o usuário usa hoje.

O Android é o diferencial: nenhum projeto aberto cobre PC → Android com passagem de cursor pela borda.

## 2. O usuário e as preferências
- Fala **português do Brasil**, tom informal (usa "kkkk"). Responda em português, de forma **concisa e direta**.
- Valoriza **facilidade de configuração e uso no dia a dia** (o ShareMouse é a referência de UX): descoberta automática, mapa visual de monitores, rodar como serviço.
- Quer avançar **parte por parte**, uma tarefa de cada vez, sempre com teste.
- Ele usa **Windows** (shell: PowerShell 5.1, sem `&&`/`||`; use `;`). Rust já está instalado (cargo 1.100.1).
- Projeto em `G:\megazord`.
- Ele prefere honestidade: já corrigi erros meus em conversas anteriores (por exemplo, Bluetooth HID não serve como fallback do próprio celular). **Se você não verificou algo, diga.**
- **Regra dele sobre diagnóstico:** se um build/erro não puder ser reproduzido ou o log não estiver acessível, não fique em ciclos de tentativa e erro. Faça uma checagem rápida e, se continuar oculto, **pare e peça a ele o trecho exato** (linhas `e:`, stacktrace ou um comando local).
- Dica prática: o **primeiro** `cargo build/test` demorou ~16 minutos (download e compilação de dependências, principalmente `windows` e `tokio`). Não é travamento; rode em segundo plano e não cancele. Depois fica em cache.

## 3. Decisões já tomadas
- **Linguagem:** Rust no núcleo (workspace Cargo). Kotlin no app Android.
- **Arquitetura:** o *servidor* é o PC com o mouse e teclado físicos. Os *clientes* (outro Windows e o Android) recebem eventos.
- **Rejeitado:** decompilar ShareMouse/Phone Link/Multi Control (EULA proíbe, código ofuscado, frágil).
- **Testado e descartado pelo usuário:** Lan Mouse ("não funcionou"). Alternativas prontas ainda não testadas por ele: Mouse without Borders (PowerToys), Deskflow. Ele quer o próprio app mesmo assim.
- **Referências abertas para consultar:** Deskflow / Input Leap (captura e borda), Lan Mouse (arquitetura em Rust), PowerToys Mouse without Borders (injeção e clipboard no Windows), scrcpy (controle de Android via ADB).

## 4. Estratégia do Android (importante)
O PC manda sempre os mesmos eventos ao app Android. O app escolhe um **`InputBackend`** com **fallback automático**, e anuncia o que consegue fazer via `Capabilities` na mensagem `Hello`:

1. **Shizuku / ADB sem fio** (principal): injeta eventos com permissão de shell. Cursor emulado, baixa latência, sem root.
2. **AccessibilityService** (fallback): só toques, gestos e texto, sem cursor real.
3. **Bluetooth HID** (avançado, opcional): **só funciona se o PC for o host HID** e o celular o periférico. Um app que repassa o input para o próprio Bluetooth do celular **não funciona** (o Android não é host e periférico HID ao mesmo tempo). O Windows não tem API simples para virar periférico HID.

## 5. Estado atual (em 2026-12-17)
Esqueleto criado em `G:\megazord`, e `cargo test` terminou com código 0 (o esqueleto compila). Eu só vi o final da saída (doc-tests); os testes unitários de `protocol` e `core` provavelmente passaram, mas confirme rodando `cargo test`.

```
G:\megazord
├─ Cargo.toml              (workspace; crates/*; dependências compartilhadas)
├─ README.md
├─ docs/PLANO.md           (plano por etapas)
├─ docs/HANDOFF.md         (este arquivo)
├─ android/README.md       (só descrição; sem código)
└─ crates/
   ├─ protocol/   Message, InputEvent, Capabilities, Edge, ScreenInfo; encode/decode com bincode; teste de ida e volta
   ├─ core/       Layout, Neighbors, Focus, hit_edge(); teste
   ├─ capture/    trait Capture + WindowsCapture (STUB, retorna erro)
   ├─ inject/     trait Injector + WindowsInjector (STUB, retorna erro)
   ├─ net/        send/recv com prefixo de tamanho (u32) sobre TCP; DEFAULT_PORT 24800 (sem TLS ainda)
   └─ app/        binário `megazord` com `server` / `client <ip>` (só imprime, TODO)
```

Crates externos: `serde`, `bincode 1.3`, `tokio`, `anyhow`, `thiserror`, `windows 0.58` (features: `Win32_UI_WindowsAndMessaging`, `Win32_UI_Input_KeyboardAndMouse`, `Win32_Foundation`, `Win32_System_LibraryLoader`).

## 6. Plano (resumo; detalhes em `docs/PLANO.md`)
- **Etapa 1 — Windows ↔ Windows (MVP):** 1.1 injeção `SendInput` · 1.2 captura com hooks `WH_MOUSE_LL`/`WH_KEYBOARD_LL` com supressão · 1.3 conexão TCP e `Hello` · 1.4 passagem pela borda (`Enter`/`Leave`, foco) · 1.5 hotkey de emergência para voltar o foco ao local · 1.6 clipboard de texto.
- **Etapa 2:** configuração, mDNS, pareamento por código/QR, TLS, serviço do Windows (para UAC e tela de login), reconexão.
- **Etapa 3:** bandeja e mapa de monitores arrastável (Tauri ou egui), vários monitores e DPI.
- **Etapa 4:** app Android com os backends do item 4.

**Próxima tarefa: 1.1** (implementar `WindowsInjector` com `SendInput`: movimento relativo, botões, scroll, scancode via `KEYEVENTF_SCANCODE`, com um comando de teste).

## 7. Pontos de atenção técnicos
- **Evite loop de eventos:** os eventos injetados no cliente não podem ser recapturados. Marque-os (`dwExtraInfo`) ou ignore a captura quando o foco for local.
- **Supressão no hook:** em `WH_*_LL`, retornar 1 do callback bloqueia o evento. O hook precisa de thread com message loop e callback rápido (há timeout do Windows).
- **Cursor no servidor ao estar em foco remoto:** travar/esconder o cursor local e enviar deltas relativos.
- **Nunca deixar o usuário preso no remoto:** a hotkey de emergência (1.5) é obrigatória antes de testar a captura com supressão.
- **UAC / apps elevados** bloqueiam a injeção; a solução é o serviço do Windows (etapa 2).
- **Protocolo (decidido em 2.0):** JSON com `"type"` em snake_case (antes era `bincode`). Não mude os nomes sem atualizar o teste `wire_format_is_stable`; o Android depende deles.
- Android sem root: Shizuku exige ativar depuração sem fio e reativar após reiniciar o celular. Samsung (One UI) costuma aceitar bem.

## 8. Como trabalhar
1. Confirme o estado: `cd G:\megazord; cargo test`.
2. Faça **uma tarefa do plano por vez**, com teste, e atualize os checkboxes do `README.md`.
3. Ao terminar, explique em poucas linhas o que foi feito, o que foi **testado de verdade** e o que **não** foi (testes que exigem dois PCs, por exemplo, só o usuário consegue fazer; peça-lhe passos claros).
4. Não afirme que algo funciona sem ter rodado.
