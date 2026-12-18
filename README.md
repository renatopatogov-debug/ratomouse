# Megazord

Compartilhamento de mouse/teclado entre 2 Windows + 1 Android (estilo Input Director / ShareMouse).

## Estrutura
| Pasta | Função |
|---|---|
| `crates/protocol` | Mensagens e serialização (compartilhado com o app Android) |
| `crates/core` | Layout de telas, detecção de borda, foco |
| `crates/capture` | Captura de entrada no servidor (hooks do Windows) |
| `crates/inject` | Injeção de entrada no cliente (`SendInput`) |
| `crates/net` | Transporte TCP (depois TLS, pareamento, mDNS) |
| `crates/app` | Executável `megazord` |
| `android/` | App Kotlin (backends: Shizuku/ADB, Acessibilidade, BT HID) |

## Etapas
1. [x] Windows ↔ Windows: captura, injeção, protocolo, borda
   - [x] 1.1 Injeção com `SendInput` (`megazord inject-test`)
   - [x] 1.2 Captura com hooks e supressão (`megazord capture-test [--block]`)
   - [x] 1.3 TCP, Hello/Capabilities e ping (`megazord server` / `megazord client <ip>`; testado em loopback e entre 2 PCs, ~4 ms)
   - [x] 1.4 Passagem pela borda (`megazord server [left|right|top|bottom]` / `client <ip>`; testado em 2 PCs)
   - [~] 1.5 Hotkey de emergência (Ctrl+Alt+Pause integrada ao foco; falta testar na prática)
   - [x] 1.6 Clipboard de texto, sincronizado na troca de foco (testado em 2 PCs)
2. [ ] Descoberta, pareamento, serviço do Windows
   - [x] 2.0 Protocolo em JSON (testado em 2 PCs)
   - [x] 2.1 Configuração em `megazord.toml` ao lado do executável (`megazord config`; testado em 2 PCs)
   - [x] 2.2 Descoberta automática por mDNS (testada em 2 PCs)
   - [x] 2.3 TLS com pareamento por código (`megazord pair`; testado em 2 PCs)
   - [x] 2.4 Copiar e colar arquivos, até 2 GB (testado nos 2 PCs; arrastar e soltar fica para depois da etapa 3)
3. [ ] Interface com mapa de monitores
4. [ ] App Android (mensagem `Capabilities` + backends com fallback)
