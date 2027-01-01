# Dispositivos: celulares e outros computadores

Como o KalangOS se liga a Android, iPhone e Windows: arquivos, mensagens,
notificações e acesso remoto. O desenho das telas está em
[dispositivos-ux.md](dispositivos-ux.md).

**Estado (2026-12-30):** arquivos, mensagens e tela remota entre o KalangOS e o
Android (app em `app/`, instalado à mão). Falta Windows e iPhone.

## Peças

| Peça | Papel |
|---|---|
| `link/` (Rust) | Protocolo e segurança, iguais em todas as plataformas |
| Shell do KalangOS | Processo que atende os aparelhos, página nas Configurações, balões |
| App Flutter (Android, iOS, Windows) | Telas comuns; usa a `link/` por FFI |
| Partes nativas do app | Kotlin (notificações, serviço), Swift (folha de compartilhar), Win32 |

A biblioteca não acha os aparelhos: cada sistema tem a sua API de mDNS (Avahi no
Linux, NsdManager no Android, Bonjour no iOS, DnsServiceBrowse no Windows). O
serviço se chama `_kalango._tcp`, porta TCP 28740, com `id=` no registro TXT.

## Decisões

- O app se chama **KalangOS Link** (2026-12-30).
- O QR code do pareamento abre `https://kalangos.org/conectar` (2026-12-30). A
  página entra no ar junto com o primeiro app que se possa instalar.

## Segurança

- Cada aparelho cria um par de chaves X25519. A chave é a identidade: nome e
  endereço IP não provam nada.
- O canal é Noise XX com ChaCha20-Poly1305 (biblioteca `snow`). O protocolo é
  nosso; os algoritmos de criptografia, não: não escrever versões próprias.
- Pareamento por QR code (`link/src/invite.rs`): o celular confere a chave do PC
  e prova que leu a tela dele com um segredo de uso único.
- Pareamento por código de 6 números, como alternativa. Quem atende promete o
  seu número primeiro: na ordem contrária (versão 1), um invasor testava códigos
  em silêncio até acertar. O motivo está em `link/src/pairing.rs`; não inverter.
- O PC só aceita parear com a página aberta, e mostra no máximo 3 códigos por vez.
- Quem não está pareado não faz mais nada, nem descobre o nome do PC.
- Remover um aparelho corta a sessão aberta (em até 2 s se a remoção veio de
  outro processo).

Limites aceitos: quem se conecta ao PC consegue ver a chave pública dele e
reconhecê-lo em outra rede; muitos endereços na mesma rede podem ocupar as vagas
de conexões novas, sem afetar as sessões abertas; se a conexão cair no instante
da confirmação, só um lado guarda o pareamento (parear de novo resolve).

## Tela remota

Um pedido (`Message::Screen`) na mesma conexão cifrada: vídeo H.264 num sentido,
toques e teclas no outro (`link/src/screen.rs`). Vale nos dois sentidos entre
KalangOS e Android.

| | Mostrar a tela | Ver a tela |
|---|---|---|
| KalangOS | `src/shell/remote.rs`: `wf-recorder`, mouse e teclado virtuais do labwc | `src/shell/screen_view.rs`: `kalango-shell --tela=ID`, decodifica com o `ffmpeg` |
| Android | `ScreenShareService.kt` (captura) e `ControlService.kt` (Acessibilidade) | `ScreenPlayer.kt` (MediaCodec) |

A captura e a janela falam com a biblioteca por um par de sockets locais, com
pacotes de tamanho, tipo e conteúdo. Se a rede atrasa, quadros são descartados
e o vídeo recomeça numa imagem completa, em vez de acumular atraso.

Regras, porque o labwc não pede consentimento para capturar a tela nem para
injetar mouse e teclado:

- só um aparelho marcado como **Meu** pode pedir (a biblioteca recusa os outros);
- a pessoa aceita **a cada vez**, e escolhe entre ver e controlar; sem resposta em
  60 s, recusa. No Android há ainda a pergunta do sistema;
- enquanto dura há um aviso que fica por cima de tudo, com **Parar**. Fechar o
  aviso, **Super+Esc** ou bloquear a tela encerram; sem o aviso (servidor de
  notificações caído) nada é mostrado;
- um aparelho por vez, e durante a sessão não dá para parear nem mudar de quem é
  um aparelho: quem controla de longe não se dá mais permissão;
- o texto digitado nunca vai como argumento de programa.

Limites: o Android esconde as telas protegidas (senhas, bancos, filmes) e
encerra ao bloquear; o controle exige ligar o KalangOS Link uma vez na
Acessibilidade; antes do Android 13, campos de senha não aceitam texto do
computador. O PC mostra só o monitor principal e sem som. Ainda não há a pausa
do controle remoto quando alguém mexe no mouse do PC.

No celular, a tela do PC funciona como touchpad (`RemoteGestures`): o dedo move
o cursor e o toque clica nele, porque os botões ficam pequenos demais para o
dedo. Mover sem apertar é um `Touch` com `phase: move` sem `down` antes. O app
desenha o próprio cursor, sem esperar o vídeo.

**App fora da tela.** Com o controle ligado na Acessibilidade, o Android mantém o
processo do app vivo depois de tirá-lo dos recentes, e sem ele corta a rede sem
avisar. Nos dois casos o PC via uma conexão que ninguém atendia. Por isso:

- a tela do app destruída encerra as conexões (`Core.leave`), menos durante uma
  transmissão, que tem o próprio aviso com **Parar**;
- em segundo plano o pedido vira uma notificação (`AskNotice`);
- o PC pergunta se o celular responde (`Session::is_alive`, 3 s) antes de dizer
  "Aceite o pedido", e o app faz o mesmo ao voltar para a tela;
- há uma tela só do app (`singleTask`): os avisos do núcleo vão para a última.

Teclas de `Input::Key` (o resto é ignorado):

- escrever: `enter`, `tab`, `backspace`, `delete`, `escape`, `up`, `down`, `left`,
  `right`, `line-start`, `line-end`, `page-up`, `page-down`;
- celular: `back`, `home`, `recents` (`escape` também volta);
- KalangOS: `menu` (menu de apps).

## O que cada plataforma permite

Pesquisado na documentação oficial em 2026-12-30; nada disso foi testado em
aparelho ainda.

| Função | Android | iPhone | Windows |
|---|---|---|---|
| Enviar e receber arquivos | sim | sim, pela folha de compartilhar ou com o app aberto | sim |
| Mensagens entre os aparelhos | sim | com o app aberto | sim |
| Notificações dele no PC | sim, e responder | só por Bluetooth (ANCS), sem responder com texto | sim, com app empacotado (MSIX) |
| Ver a tela dele no PC | sim, com consentimento a cada vez | sim, iniciado pela pessoa | sim |
| Controlar a tela dele pelo PC | sim, por acessibilidade | **não existe API** | sim, menos janelas de administrador |
| Controlar o KalangOS por ele | sim | sim, com o app aberto | sim |

Condições que pesam no projeto:

- **Android 17 (target 37):** mDNS e TCP na rede local exigem a permissão
  [`ACCESS_LOCAL_NETWORK`](https://developer.android.com/privacy-and-security/local-network-permission).
- **Android, conexão viva:** serviço em primeiro plano do tipo
  [`connectedDevice`](https://developer.android.com/develop/background-work/services/fgs/service-types).
- **Android, fora da loja:** a pessoa precisa
  ["permitir configurações restritas"](https://support.google.com/android/answer/12623953)
  para notificações e acessibilidade; a
  [verificação de desenvolvedor](https://developer.android.com/developer-verification/guides)
  chega a todos os APKs em 2027.
- **Android, códigos de login:** vêm
  [ocultos nas notificações](https://developer.android.com/about/versions/15/behavior-changes-all)
  desde o Android 15.
- **Android, segundo plano:** medido num Redmi 9T (Android 15) em 2026-12-30: a
  conexão de um app fora da tela é cortada em cerca de 10 s, até com o seletor de
  arquivos aberto. O envio reconecta sozinho; para receber com o app fechado é
  preciso um serviço em primeiro plano.
- **iPhone, segundo plano:** o sistema
  [suspende o app em segundos](https://developer.apple.com/documentation/uikit/extending-your-app-s-background-execution-time);
  não há conexão TCP sempre viva.
- **iPhone, notificações:** o
  [ANCS](https://developer.apple.com/library/archive/documentation/CoreBluetooth/Reference/AppleNotificationCenterServiceSpecification/Specification/Specification.html)
  dispensa app, mas precisa de teste real com o bluez. O encaminhamento oficial
  ([AccessoryNotifications](https://developer.apple.com/documentation/accessorynotifications))
  só vale para clientes da União Europeia.
- **iPhone, custo:** conta de US$ 99 por ano e um Mac (ou CI com macOS) para compilar.
- **AirDrop:** não há API pública; um iPhone sem o nosso app não troca arquivos conosco.
- **Windows:** a Microsoft Store
  [assina de graça](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options);
  fora dela o certificado é pago.
- **labwc 0.8.3:** captura por `wlr-screencopy` (não tem `ext-image-copy-capture`),
  entrada por `zwlr_virtual_pointer` e `zwp_virtual_keyboard`.

## Etapas

1. Biblioteca, com revisão de segurança.
2. No KalangOS (0.1.1-40): processo em segundo plano (`src/shell/devices.rs`,
   `kalango-shell --dispositivos`), portas 28740–28747 no firewall só para a rede
   local, Configurações → Dispositivos e "Enviar para um aparelho" no Thunar.
   Falta: QR code na página e bloco no painel rápido.
3. App Android: parear, arquivos, mensagens, notificações.
4. App Windows.
5. App iPhone, com teste do ANCS.
6. Tela remota entre KalangOS e Android, nos dois sentidos (feita).
7. Fora de casa: um retransmissor no servidor que só vê dados cifrados.

## Testar

```sh
cd link && cargo test
KALANGO_LINK_DIR=/tmp/pc cargo run -- servir --parear      # um terminal
KALANGO_LINK_DIR=/tmp/cel cargo run -- parear 'CONVITE'    # outro, com o texto mostrado
```

O convite do programa de teste leva só o endereço da rota padrão; com uma VPN
ligada pode ser o errado. O shell deve pôr os endereços de todas as placas.

No celular: `app/nativo.sh`, `flutter build apk --release --target-platform
android-arm64` e `adb install -r`. Logo depois de instalar, a MIUI ignora o
primeiro toque simulado pelo adb: não é defeito do app.
