# Dispositivos: celulares e outros computadores

Como o KalangOS se liga a Android, iPhone e Windows: arquivos, mensagens,
notificações e acesso remoto. O desenho das telas está em
[dispositivos-ux.md](dispositivos-ux.md).

**Estado (2026-12-30):** existe só a biblioteca `link/` e o programa de teste
`kalango-link`. Ela ainda não está no shell, no pacote nem na ISO, e não há apps.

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

- Acesso remoto será uma permissão à parte, desligada por padrão, por aparelho.
  O labwc não pede consentimento para capturar a tela nem para injetar mouse e
  teclado: a pergunta e o aviso na tela têm de ser nossos.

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
2. No KalangOS: processo em segundo plano, porta no firewall, Configurações →
   Dispositivos, painel rápido e "Enviar para" no Thunar.
3. App Android: parear, arquivos, mensagens, notificações.
4. App Windows.
5. App iPhone, com teste do ANCS.
6. Acesso remoto: primeiro controlar o KalangOS pelos outros, depois o inverso.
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
