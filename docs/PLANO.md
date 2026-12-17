# Plano do Megazord

Objetivo: 2 Windows + 1 Android compartilhando mouse e teclado, com a facilidade do ShareMouse / Input Director.

## Decisões já tomadas
- Rust no núcleo, workspace em `crates/`. Kotlin no app Android.
- O servidor é o PC com mouse e teclado físicos. Os clientes recebem eventos.
- O Android usa backends com fallback: Shizuku/ADB, depois Acessibilidade (BT HID só em modo avançado).
- O cliente anuncia o que sabe fazer na mensagem `Capabilities`.

## Etapa 1 — Windows ↔ Windows (MVP)
| # | Tarefa | Pronto quando |
|---|---|---|
| 1.1 | Injeção com `SendInput` (movimento relativo, botões, scroll, scancode) | Comando de teste move o cursor e digita |
| 1.2 | Captura com hooks `WH_MOUSE_LL` / `WH_KEYBOARD_LL` e supressão de eventos | Eventos impressos no console, com opção de bloqueá-los |
| 1.3 | Conexão TCP, `Hello`/`Capabilities`, ping | Cliente conecta ao servidor por IP |
| 1.4 | Passagem pela borda: `Enter`/`Leave`, foco local ou remoto | O cursor cruza a tela e controla o outro PC |
| 1.5 | Hotkey de emergência para voltar o foco ao local | Nunca fica preso no remoto |
| 1.6 | Clipboard de texto | Copiar em um PC e colar no outro |

Risco: o UAC e os apps elevados bloqueiam a injeção. Isso é resolvido na etapa 2.

## Etapa 2 — Usabilidade
- Arquivo de configuração (layout, nome, porta).
- Descoberta automática por mDNS.
- Pareamento por código ou QR, e TLS.
- Serviço do Windows (funciona na tela de login e com UAC).
- Reconexão automática.

## Etapa 3 — Interface
- Ícone na bandeja e mapa de monitores arrastável (Tauri ou egui).
- Suporte a vários monitores e DPI.

## Etapa 4 — Android
| # | Tarefa |
|---|---|
| 4.1 | App Kotlin que conecta e fala o protocolo (`Hello` + `Capabilities`) |
| 4.2 | Backend Shizuku/ADB sem fio: injeta toque e movimento (cursor emulado) |
| 4.3 | Backend Acessibilidade como fallback (toques, gestos, texto) |
| 4.4 | Troca automática de backend e tela de status |
| 4.5 | O Android passa a ser mais um destino do layout |
| 4.6 | (Opcional) BT HID com o PC como host |

Decisão pendente: como compartilhar o protocolo com o Kotlin. As opções são reimplementar a serialização, ou migrar para um formato simples como Protobuf/CBOR em vez de `bincode`. Decidir antes da etapa 4, de preferência na etapa 2.

## Ordem de trabalho
Uma tarefa por vez, sempre com teste. Começamos pela 1.1.
