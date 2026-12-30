# Dispositivos: especificação de uso

Ligar o PC com KalangOS a celulares Android, iPhones e PCs com Windows: parear
uma vez e, depois, enviar arquivos, trocar mensagens, ver no PC as notificações
do celular e abrir a tela do PC de longe.

Este documento diz **o que a pessoa vê e faz**. Os textos entre aspas são os
textos finais; os da interface estão em inglês e português no fim (seção 6).
O protocolo está em `link/src`; o que ele precisa ganhar está na seção 8. As
peças, a segurança e as fontes de cada limite estão em
[dispositivos.md](dispositivos.md).

**Nomes.** Página e bloco: *Devices* / *Dispositivos*. No meio das frases, em
português, "aparelho" (como na página do Bluetooth). App: **KalangOS Link**, o
mesmo nome em todas as plataformas e idiomas.

**Etapas.** `E1` parear, arquivos e mensagens · `E2` notificações do Android ·
`E3` acesso remoto. Uma função que ainda não existe **não aparece** na
interface (nada de botão desligado com "em breve").

## O que cada plataforma permite

A interface só mostra o que o aparelho ligado consegue fazer.

| | Android | iPhone | Windows |
|---|---|---|---|
| Enviar para o PC | sim | sim, pela folha de compartilhar ou pelo app | sim |
| Receber do PC | sim, a qualquer hora com "Manter conectado" | só com o app aberto na tela | sim, com o app na bandeja |
| Mensagens | sim | chegam quando o app abre | sim |
| Notificações dele no PC | sim, com permissão (E2) | **não**: o iOS não deixa um app ler as dos outros | não nesta versão |
| Ver e controlar o PC a partir dele | sim (E3) | sim (E3) | sim (E3) |
| Ser controlado pelo PC | depois, com permissões (seção 7) | **não**: o iOS não permite | depois |

---

## 1. Princípios e metas

1. **Parear é a única configuração.** O resto funciona com o padrão. Permissões
   do celular são pedidas quando a função é usada, nunca na abertura do app.
2. **O que é meu não pergunta; o que é dos outros sempre pergunta.** Quem decide
   se um aparelho é "meu" é a pessoa, em cada lado. Sem resposta, é de outra pessoa.
3. **Nada se abre nem se executa sozinho.** Arquivo recebido é guardado; link
   recebido vira um botão.
4. **Todo problema diz a saída.** Uma frase com o que houve, uma com o que fazer.
   Nunca "erro de protocolo" ou número de porta.
5. **Quem está sendo visto sabe disso o tempo todo** e para com um clique.

| Meta | Valor |
|---|---|
| Parear, no celular (app já instalado, sem contar os diálogos do sistema) | até 3 toques |
| Parear, no PC | até 3 cliques, com as Configurações na dock |
| Do QR lido ao "Conectado" nos dois lados | menos de 3 s |
| Primeira vez completa, por quem nunca viu | 60 s em 4 de 5 pessoas |
| Enviar uma foto aberta na galeria para o próprio PC | 3 toques no celular, 0 cliques no PC |
| Enviar um arquivo do Thunar, com um aparelho pareado | 2 cliques |
| App aberto → PC aparece como conectado (mesma rede) | menos de 2 s |
| Parar o acesso remoto | 1 clique ou 1 atalho; última imagem enviada em até 0,5 s |
| Perguntas ao receber entre os próprios aparelhos | 0 |
| Senha de administrador em qualquer passo | nenhuma |

---

## 2. Primeiro uso

### Como o PC chama a atenção

- **Um balão, uma vez na vida**, 5 minutos depois do primeiro login de uma
  instalação nova: "Connect your phone" / "Conecte seu celular", com
  **Connect** e **Not now**. Nunca na ISO live, nunca repete, respeita o "Não
  perturbe" (nesse caso fica só na lista). Marca em
  `~/.local/state/kalango/dispositivos-aviso`.
- Quem atualizou não recebe o balão: a novidade vai nas notas da versão
  (`distro/pacotes/novidades`).
- O item **Dispositivos** na barra lateral das Configurações. O bloco no painel
  rápido só aparece depois do primeiro pareamento, como já é com a VPN.

### O caminho principal: QR code

O QR é o padrão porque identifica o PC certo sem a pessoa comparar nada e leva
o endereço junto: funciona mesmo em rede que esconde os aparelhos uns dos outros
na busca automática.

| | PC | Celular |
|---|---|---|
| 1 | Abre Configurações → Dispositivos (ou "Connect" no balão). Sem nenhum aparelho pareado, o QR **já está na tela**. | |
| 2 | | Abre o KalangOS Link e toca em **Connect to a computer**. O sistema pede a câmera. |
| 3 | | Aponta para o QR. No iPhone o sistema pede a rede local. |
| 4 | O QR dá lugar a "Pixel da Ana conectado". | "Conectado a sertao-pc". |
| 5 | "Whose device is this?" → **Mine** / **Someone else's** | A mesma pergunta sobre o PC. |

- Ler o QR com a **câmera comum** do celular também funciona: ele é um link
  `https://kalangos.org/conectar#...`. Com o app instalado, abre o app; sem ele,
  abre a página com os links das lojas (depois de instalar, lê-se o QR de novo).
  Os dados ficam depois do `#`, que não vai para o servidor, e essa página não
  pode ter script de terceiros.
- Chegando por link, o app **pergunta antes**: "Connect to sertao-pc?". Pelo
  leitor do próprio app, apontar já é a confirmação. Sem isso, um QR colado num
  poste parearia o celular com um desconhecido.
- O QR vale 2 minutos e uma leitura. Vencido, troca sozinho na tela.
- **O PC só aceita parear com o QR na tela.** Fechar a página, bloquear a tela
  ou passar 10 minutos encerra o modo. Fora dele, pedidos de desconhecidos são
  recusados sem avisar: ninguém numa rede pública faz aparecer janelas no PC.
- Não respondeu "de quem é"? Fica como **de outra pessoa**. Muda-se depois na
  página do aparelho.

### Quando não dá para ler o QR: código de 6 números

Para PC com Windows, câmera quebrada ou quem não enxerga o QR. É um link discreto,
nunca uma escolha em pé de igualdade: "Can't scan? Use a code" /
"Não consegue ler? Use um código".

1. No app: o mesmo link → lista dos PCs que estão com a página aberta → toca no seu.
2. Os dois mostram o mesmo número, `482 193`, grande.
3. Nos dois: "Is the number the same on both?" → **Yes, it's the same** / **No**.

A pessoa **compara**, não digita. Se o PC não aparecer na lista, há "Type the
address", e a página do PC mostra o endereço a digitar; o passo 2 é igual.
"No", ou 2 minutos sem resposta, cancela nos dois lados.

### Quando não se acham

O app tenta os endereços do QR por 8 s e então mostra **uma** causa, a mais
provável, com "Try again" sempre embaixo.

| Situação | Como saber | O que a tela oferece |
|---|---|---|
| Celular só com dados móveis | sem Wi-Fi ativo | "Turn on Wi-Fi" |
| VPN ligada no celular ou no PC | API do sistema; no PC, `Device.vpn-active` | "Pause the VPN and try again" |
| Rede local negada (iPhone) | nenhuma conexão sai | botão para os Ajustes do app |
| Rede de convidados, ou rede diferente | nenhuma das anteriores | conectar ao Wi-Fi do PC, cujo nome vem no QR; se a rede separa os aparelhos, usar o roteador do celular |

- **Firewall do KalangOS:** resolvido sem a pessoa. Ligar os Dispositivos libera
  a porta só para a rede local e desligar fecha, sem senha (seção 8). Se falhar,
  a página do PC mostra o aviso `firewall` da seção 6.
- **Roteador do celular:** a saída para rede de convidados, hotel e empresa. O
  PC conecta ao Wi-Fi do celular e o mesmo QR (atualizado) funciona.
- **Fora de casa:** não funciona pela internet nesta versão, e o app diz isso em
  vez de girar: "Your computer is not on this network".

---

## 3. Fluxos

### Meu aparelho × de outra pessoa

| | Meu | De outra pessoa |
|---|---|---|
| Receber arquivos | direto, com balão no fim | pergunta, 2 minutos para responder |
| Mensagens | sim | sim |
| Aparece na área de trabalho | sim, pode desligar | não |
| Notificações espelhadas (E2) | pode ligar | não oferece |
| Pedir acesso remoto (E3) | sim, o PC pergunta sempre | não oferece |
| Com a tela do PC bloqueada | recebe | recusa: "O computador está bloqueado" |

Arquivos vão para a pasta de Downloads da pessoa (`XDG_DOWNLOAD_DIR`). Nome
repetido ganha "(1)"; nada é substituído. Sem espaço, recusa **antes** de começar.

### Enviar do PC

1. **Thunar, botão direito → "Enviar para um aparelho"** (`kalango-shell --enviar
   %F`). Com um só aparelho pareado, envia na hora. Com mais, abre a janela
   **Enviar para** (seção 4), com o último usado já selecionado: Enter envia.
   A ação não aparece em pastas nesta versão.
2. **Arrastar na área de trabalho:** cada aparelho "meu" conectado ganha um ícone
   ao lado da Lixeira. Soltar um arquivo da área de trabalho nele envia uma cópia
   (o original fica). Dois cliques abrem a página do aparelho. O destino acende
   como as pastas já fazem.
3. **Painel rápido:** bloco Dispositivos → aparelho → seletor de arquivos.
4. **Página do aparelho:** botão "Send files".

Arrastar **do Thunar** para o ícone ou para uma janela do shell não funciona: a
área de trabalho só arrasta os próprios ícones e o winit 0.30 não recebe arquivos
no Wayland. Não desenhar "solte aqui" em nenhuma tela do PC.

Durante o envio, um só balão com progresso e **Cancel** (só se passar de 3 s).
No fim ele vira "Enviado para Pixel da Ana" e some como os outros.

**O outro está fora de alcance?** O envio fica na fila e sai sozinho quando ele
aparecer; o balão diz isso. Para o iPhone o texto é "Open KalangOS Link on your
iPhone to receive it", porque só assim funciona. A fila vale 24 h, guarda o
caminho (não uma cópia) e pode ser cancelada na página do aparelho.

### Enviar do celular

1. Galeria ou qualquer app → Compartilhar → **KalangOS Link** → computador.
   No Android, o computador usado por último aparece direto na folha de
   compartilhar, o que tira um toque.
2. A folha mostra o progresso e "Sent". Pode ser fechada: no Android o envio
   segue com a notificação do sistema; no iPhone, a folha avisa para mantê-la
   aberta em arquivos acima de 50 MB.
3. Link e texto compartilhados chegam como mensagem. No PC, o balão tem
   **Open link** ou **Copy**.

### Receber no PC

- **Meu aparelho:** balão no fim, "3 arquivos de Pixel da Ana", com **Open
  folder** e, se for um só, **Open**. Acima de 3 s, o balão de progresso.
- **De outra pessoa:** balão com nomes, quantidade e tamanho, e **Accept** /
  **Decline**. Fica até responder ou vencer. No "Não perturbe" vai só para a
  lista, com os mesmos botões. Aceitar vale para aquele envio.
- Interrompido: os arquivos completos ficam, o incompleto some, e o balão diz
  quantos chegaram.

### Mensagens

Texto entre dois aparelhos pareados; não é grupo nem passa pela internet.
Serve para mandar a si mesmo um link, um código, um endereço, ou falar com quem
está na mesma rede.

- Conversa na página do aparelho, nos dois lados. Enter envia, Shift+Enter quebra
  a linha. Estados: enviando, entregue, "será enviada quando ele se conectar".
  Sem "lida" e sem "digitando".
- Balão no PC: texto, **Reply** (abre a conversa com o cursor no campo) e
  **Copy** ou **Open link**. Responder dentro do balão fica para depois: a camada
  dos balões não recebe teclado, de propósito.
- Histórico das últimas 1.000 mensagens por aparelho, só no disco de cada um
  (`~/.local/share/kalango/dispositivos/mensagens/`, 0600). "Clear conversation"
  apaga deste lado; esquecer o aparelho apaga junto.

### Notificações do celular no PC (E2, só Android)

1. Liga-se na página do aparelho no PC **ou** no app; o consentimento é sempre no
   celular. O app explica em uma tela, abre a tela do Android e reconhece a volta.
2. No PC, o balão de sempre: `WhatsApp · Pixel da Ana`, com título e texto. O nome
   do celular **sempre** aparece: nada que venha dele pode passar por aviso do
   sistema. Nunca é crítica e segue o "Não perturbe" e a tela cheia do PC.
3. O × dispensa nos dois. "Limpar" limpa só o PC. O que é lido no celular some do PC.
4. Ao conectar, as que já estavam no celular entram só na lista, sem balões.
5. **Quais apps** escolhe-se no celular: o que está desligado nem sai dele. Todos
   vêm ligados, menos os de música, chamadas em curso, downloads e outros avisos
   permanentes. Nas Configurações → Notificações do PC, o celular é **um** item.
6. O Android esconde o texto de avisos com códigos de acesso. Mostrar "Sensitive
   content hidden by Android", sem prometer o código.
7. O conteúdo fica só na memória do PC (o histórico já some ao sair da sessão).

No iPhone, a página do aparelho diz em uma linha que o iOS não permite. Não há
chave desligada.

### Acesso remoto à tela do PC (E3)

> Feito em 2026-12-30 com três diferenças: em vez da permissão por aparelho (item
> 1), só os marcados como "Meu" podem pedir; a pergunta e a faixa são
> notificações críticas, no canto, e não diálogo e faixa próprios (itens 2 e 3);
> falta a pausa do item 5 e o balão do item 7. Ver
> [dispositivos.md](dispositivos.md#tela-remota).

1. Desligado por padrão. A pessoa liga, na página do aparelho no PC, **Can ask
   to see the screen**. Só então o botão **View screen** do app funciona; antes, ele
   explica onde ligar.
2. No PC, diálogo por cima de tudo, inclusive tela cheia: "Pixel da Ana quer ver
   sua tela" → **View only** / **View and control** / **Decline**. O foco começa
   em Decline. Sem resposta em 60 s, recusa. Enter e espaço não valem no primeiro
   segundo, para quem estava digitando não aceitar sem querer.
3. Enquanto durar, uma **faixa fixa** no alto da tela, por cima de qualquer
   janela e de tela cheia, em todos os monitores: ponto vermelho, quem é, o que
   pode, e **Stop**. Não se arrasta nem se esconde; aparece também para quem vê
   de longe.
4. Parar: **Stop** na faixa, **Super+Esc** ou bloquear a tela. Encerra sem
   perguntar. Se a faixa não puder ser desenhada, a sessão não começa; se o
   processo dela cair, a sessão termina.
5. Quem está no PC manda: mexer no mouse ou teclado do PC pausa o controle
   remoto por 1 s.
6. Durante a sessão, parear, mudar "de quem é", ligar permissões e aceitar outro acesso ficam
   bloqueados: quem controla de longe não pode se dar mais permissão.
7. No fim, balão "O acesso remoto terminou", com a duração.

Cada sessão pergunta. "Permitir sempre", para acessar o PC sem ninguém na frente,
fica para depois e precisa de revisão de segurança própria.

---

## 4. Telas no PC

### Página Configurações → Dispositivos

Página **16** em `sections`, mostrada depois do Bluetooth:
`order: [0, 1, 16, 2, 3, ...]` em `ui/screens/settings.slint`, sem renumerar.
Arquivo próprio, `ui/screens/devices_page.slint` (o `settings_pages.slint` já tem
mais de 4.300 linhas); para isso, exportar de lá `Page`, `Panel`, `Row`,
`Segmented`, `EmptyNotice`, `DetailRow` e `FormHint`. Dados num global `Devices`
em `ui/devices.slint`, como `ui/notifications.slint`.

Sem nenhum aparelho:

```
 Dispositivos
 ┌───────────────────────────────────────────────────────────────┐
 │  ┌─────────────┐   Conecte seu celular                        │
 │  │ ▓▓ ▓ ▓▓ ▓▓  │   1. Instale o KalangOS Link no celular      │
 │  │ ▓ ▓▓▓ ▓  ▓  │   2. Abra o app e aponte para este código    │
 │  │ ▓▓ ▓  ▓▓▓▓  │                                              │
 │  │ ▓  ▓▓ ▓ ▓▓  │   Rede do computador: Casa_5G                │
 │  └─────────────┘   Não consegue ler? Use um código            │
 └───────────────────────────────────────────────────────────────┘
   Os aparelhos falam direto entre si, com criptografia. Nada
   passa por servidores.
```

QR sempre preto sobre branco, com margem de 4 módulos, nos três temas, ≥ 200 px.
Gerar com `qrcodegen` (MIT, sem dependências).

Com aparelhos:

```
 Dispositivos
 ┌───────────────────────────────────────────────────────────────┐
 │ Dispositivos                                            (●  ) │
 │ Visível como sertao-pc para os seus aparelhos                 │
 └───────────────────────────────────────────────────────────────┘
 MEUS APARELHOS
 ┌───────────────────────────────────────────────────────────────┐
 │ [cel] Pixel da Ana                         Conectado · 82%  > │
 │ [cel] iPhone                    Abra o app nele para enviar > │
 └───────────────────────────────────────────────────────────────┘
 DE OUTRAS PESSOAS
 ┌───────────────────────────────────────────────────────────────┐
 │ [pc]  NOTEBOOK-JOAO                         Fora de alcance > │
 └───────────────────────────────────────────────────────────────┘
 ( + Conectar outro aparelho )
```

Dentro de um aparelho (a mesma página, com voltar):

```
 <  Pixel da Ana                                       Conectado
 ( Enviar arquivos )
 ┌───────────────────────────────────────────────────────────────┐
 │ De quem é este aparelho          [ Meu | De outra pessoa ]    │
 │ Os arquivos dele chegam sem perguntar                         │
 │ Mostrar na área de trabalho                            (●  )  │
 │ Notificações do celular                                (  ○)  │  E2
 │ Pode pedir para ver a tela                             (  ○)  │  E3
 └───────────────────────────────────────────────────────────────┘
 ENVIANDO                       (só quando há algo na fila)
 │ relatorio.pdf · 4,2 MB          Aguardando o aparelho  Cancelar│
 MENSAGENS                                      Limpar conversa
 ┌───────────────────────────────────────────────────────────────┐
 │                                   https://exemplo.org  14:02  │
 │ Achei o endereço                                        14:03 │
 │ [ Mensagem                                       ] ( Enviar ) │
 └───────────────────────────────────────────────────────────────┘
 Pareado em 30 dez 2026                         Esquecer aparelho
```

| Parte | Reaproveitar |
|---|---|
| Painéis, linhas, chave | `Panel`, `Row` (`ui/screens/settings_pages.slint`), `Toggle` (`ui/components/widgets.slint`) |
| Linha de aparelho | desenho de `BtRow` (mesmo arquivo), com 56 px |
| Meu / de outra pessoa | `Segmented` |
| Botões | `PillButton`; "Esquecer" com `ForgetLink` (`ui/components/wifi_list.slint`) e confirmação |
| Títulos de seção, vazio, detalhes | `SectionLabel` (`widgets.slint`), `EmptyNotice`, `DetailRow` |
| Campo da mensagem | `FieldBox` |
| Abrir direto num aparelho | `settings:16` e `$XDG_RUNTIME_DIR/kalango-settings.pagina`, estendidos com o id (`16:<id>`) |

Ícones novos em `ui/icons/` (traço, 24×24): `phone`, `tablet`, `laptop`, `send`,
`message`. O campo da mensagem não pode estar num `if` recém-criado quando recebe
o foco (o foco se perde no winit; ver `CLAUDE.md`).

### Painel rápido

Bloco novo depois do Bluetooth (`c-devices` na conta de `ui/screens/quick_settings.slint`),
só com um aparelho pareado ou mais. `Tile` com setinha: tocar liga/desliga;
a setinha abre a lista ali mesmo, com `ConnRow`, como na VPN.

```
 ┌──────────────────────┐ ┌──────────────────────┐
 │ (bt) Bluetooth     > │ │ (cel) Dispositivos v │
 │      Desligado       │ │       Pixel da Ana   │
 └──────────────────────┘ └──────────────────────┘
 ┌───────────────────────────────────────────────┐
 │ [cel] Pixel da Ana            Enviar arquivos │
 │ [cel] iPhone                 Fora de alcance  │
 │ Configurações de dispositivos                 │
 └───────────────────────────────────────────────┘
```

Clicar no aparelho abre o seletor de arquivos (zenity, com seleção múltipla) e
fecha o painel. Desligar para tudo: some da rede e fecha a porta.

### Janela "Enviar para"

`kalango-shell --enviar ARQUIVOS...`, tela nova `ui/screens/send_to.slint`, 380×~320,
com a moldura de `ui/components/window_frame.slint` e regra `kalango-enviar` no
`rc.xml` (como `kalango-calculadora`).

```
 ┌ Enviar para ─────────────────────────── x ┐
 │ foto.jpg e mais 2 · 8,4 MB                │
 │ ┌───────────────────────────────────────┐ │
 │ │ [cel] Pixel da Ana         Conectado  │ │  <- selecionado
 │ │ [cel] iPhone       Abra o app nele    │ │
 │ │ [pc]  NOTEBOOK-JOAO  Fora de alcance  │ │
 │ └───────────────────────────────────────┘ │
 │                  ( Cancelar ) ( Enviar )  │
 └───────────────────────────────────────────┘
```

Setas escolhem, Enter envia, Esc fecha. Sem aparelhos, mostra o vazio com
"Connect a device", que leva à página 16.

### Balões

O `NotificationCard` (`ui/notifications.slint`) e o servidor (`src/shell/notifications/`):

```
 ┌───────────────────────────────────────┐  ┌───────────────────────────────────────┐
 │ [cel] Dispositivos          agora   x │  │ [wa]  WhatsApp · Pixel da Ana agora x │
 │       NOTEBOOK-JOAO quer enviar       │  │       Maria                           │
 │       contrato.pdf · 1,2 MB           │  │       Chego em dez minutos            │
 │       ( Aceitar ) ( Recusar )         │  └───────────────────────────────────────┘
 └───────────────────────────────────────┘
```

O que muda no servidor:

- **Pedido que espera resposta:** hoje o prazo é limitado a 30 s e só a crítica
  fica. Criar um tipo que fica até responder ou vencer (120 s), sem a borda
  vermelha e sem subir para cima de tela cheia.
- **Progresso:** campo no cartão (barra de 4 px, desenho do `SliderBar` sem o
  botão). Hoje, atualizar uma notificação reabre o balão; o progresso atualiza no
  lugar, no máximo 2 vezes por segundo, e não volta se a pessoa o fechou.
- **Origem:** notificação espelhada entra pela interface própria, com o id do
  celular, e **não** passa por `find_app`: um aviso do celular chamado "Thunar"
  não pode ganhar o ícone nem abrir o Thunar do PC.
- **Tela bloqueada:** nada muda; a tela de bloqueio já cobre os balões.

### Área de trabalho

Item `device:<id>` em `src/shell/desktop_icons.rs`, depois da Lixeira, enquanto o
aparelho está conectado; nada muda para quem não pareou. `drop_into` ganha o destino
"enviar" (copia, nunca move). Botão direito: Enviar arquivos, Abrir, Ocultar.

### Pedido e faixa do acesso remoto

Os dois são camadas `zwlr_layer_shell_v1` no nível Overlay, com a técnica de
`src/shell/notifications/popup.rs` (que já trata cliques). A barra superior não
serve: fica atrás de app em tela cheia e o aviso dela é trocado por outros.

```
            ┌──────────────────────────────────────────────────┐
            │ ●  Pixel da Ana está controlando a tela  [Parar] │
            └──────────────────────────────────────────────────┘
```

36 px de altura, centralizada logo abaixo da barra, fundo `Theme.panel-solid`,
borda e ponto em `Theme.danger`. Sem piscar.

---

## 5. Telas do app

Quatro telas. Material 3 no Android e Windows e controles do iOS no iPhone, com
as cores de `ui/theme.slint` (destaque ciano, escuro ou claro conforme o sistema).

```
 1. Primeira vez            2. Leitor                3. Início
 ┌──────────────────┐      ┌──────────────────┐     ┌──────────────────┐
 │     (marca)      │      │ x                │     │ KalangOS Link  + │
 │                  │      │  ┌────────────┐  │     │                  │
 │ Seu celular e    │      │  │            │  │     │ [pc] sertao-pc   │
 │ seu computador,  │      │  │  câmera    │  │     │      Conectado   │
 │ juntos           │      │  │            │  │     │                  │
 │                  │      │  └────────────┘  │     │ [pc] escritorio  │
 │ No computador:   │      │ Aponte para o    │     │      Não está    │
 │ Configurações >  │      │ código na tela   │     │      nesta rede  │
 │ Dispositivos     │      │ do computador    │     │                  │
 │                  │      │                  │     │                  │
 │ (Conectar a um   │      │ Não consegue ler?│     │                  │
 │  computador)     │      │ Use um código    │     │                  │
 └──────────────────┘      └──────────────────┘     └──────────────────┘

 4. Computador                          Folha de compartilhar
 ┌──────────────────┐                   ┌──────────────────┐
 │ <  sertao-pc   : │                   │ Enviar para      │
 │    Conectado     │                   │ 3 fotos · 9 MB   │
 │ [Arquivos][Fotos]│                   │                  │
 │ [Ver tela]    E3 │                   │ [pc] sertao-pc   │
 │──────────────────│                   │ ▓▓▓▓▓▓▓░░░  70%  │
 │ foto.jpg enviada │                   │                  │
 │ Achei o endereço │                   │ [pc] escritorio  │
 │                  │                   │      fora da rede│
 │ [ Mensagem   ][>]│                   │                  │
 └──────────────────┘                   └──────────────────┘
```

- Com um só computador, o app abre direto na tela 4.
- Mensagens e envios formam **uma** linha do tempo. Tocar num arquivo recebido abre.
- Menu ":" da tela 4: De quem é este computador, Notificações (Android), Manter
  conectado (Android), Esquecer.
- **iPhone:** fotos recebidas ficam no app, com "Save to Photos"; o resto, na
  pasta do app em Arquivos. No alto da tela 4, enquanto há algo chegando: "Keep
  the app open to receive".
- **Windows:** as mesmas telas em duas colunas; fecha para a bandeja; aceita
  arquivos arrastados do Explorer e tem um item em "Enviar para". Pareia por código.

### Permissões, só na hora do uso

Uma frase nossa antes do diálogo do sistema. Negou: a função mostra o que falta e
um botão para os Ajustes, e o resto do app continua.

| Permissão | Quando | Plataforma |
|---|---|---|
| Câmera | ao abrir o leitor | Android, iPhone |
| Rede local | na primeira conexão, logo depois do QR | iPhone; Android 17 em diante (`ACCESS_LOCAL_NETWORK`) |
| Mostrar notificações | depois do primeiro pareamento, com "Keep connected" | Android, iPhone |
| Manter conectado (serviço com aviso fixo) e exceção de bateria | ao ligar "Keep connected"; a exceção, só se o sistema derrubar a conexão | Android |
| Ler notificações | ao ligar "Phone notifications" | Android |
| Salvar em Fotos | ao tocar em "Save to Photos" | iPhone |

App Android instalado fora da loja: o Android 13 e os seguintes bloqueiam "ler
notificações" até a pessoa liberar as configurações restritas nos detalhes do app.
O app detecta e mostra esse passo. Nunca pedir localização para saber o nome do
Wi-Fi: o nome da rede do PC já vem no QR.

---

## 6. Textos

Inglês é o padrão (`@tr("...")`), português no `.po`. `{}` são nomes e números. O
app usa os mesmos textos. Nada aqui depende só de cor ou de ícone.

### Rótulos

| Onde | English | Português |
|---|---|---|
| Página e bloco | Devices | Dispositivos |
| Balão inicial, título | Connect your phone | Conecte seu celular |
| Balão inicial, botões | Connect / Not now | Conectar / Agora não |
| Chave da página | Visible as {} to your devices | Visível como {} para os seus aparelhos |
| Seções | MY DEVICES / OTHER PEOPLE'S / SENDING / MESSAGES | MEUS APARELHOS / DE OUTRAS PESSOAS / ENVIANDO / MENSAGENS |
| Botões da página | Connect another device / Send files / Forget device | Conectar outro aparelho / Enviar arquivos / Esquecer aparelho |
| Opções | Show on the desktop | Mostrar na área de trabalho |
| Opções | Can ask to see the screen | Pode pedir para ver a tela |
| QR | Computer's network: {} | Rede do computador: {} |
| Código | Type the address | Digitar o endereço |
| Conversa | Message / Send / Reply / Clear conversation | Mensagem / Enviar / Responder / Limpar conversa |
| Fila | Waiting for the device | Aguardando o aparelho |
| Janela | Send to | Enviar para |
| App, início | Your phone and your computer, together | Seu celular e seu computador, juntos |
| App, início | Connect to a computer | Conectar a um computador |
| App, leitor | Point at the code on the computer screen | Aponte para o código na tela do computador |
| App | Keep connected | Manter conectado |
| App, iPhone | Keep the app open to receive | Mantenha o app aberto para receber |
| App, iPhone | Save to Photos | Salvar em Fotos |
| App | View screen | Ver tela |
| Todos os erros | Try again / Open settings | Tentar de novo / Abrir ajustes |

### Vazio e estados

| Onde | English | Português |
|---|---|---|
| Página, título | Connect your phone | Conecte seu celular |
| Passo 1 | Install KalangOS Link on your phone | Instale o KalangOS Link no celular |
| Passo 2 | Open the app and point it at this code | Abra o app e aponte para este código |
| Rodapé | Devices talk directly to each other, encrypted. Nothing goes through servers. | Os aparelhos falam direto entre si, com criptografia. Nada passa por servidores. |
| Link do código | Can't scan? Use a code | Não consegue ler? Use um código |
| Balão inicial | Send photos, files and messages between your phone and this computer. | Envie fotos, arquivos e mensagens entre o celular e este computador. |
| Desligado | Devices is off. Your phone can't find this computer. | Dispositivos está desligado. O celular não encontra este computador. |
| "Enviar para" vazio | No devices yet. Connect your phone to send files to it. | Nenhum aparelho ainda. Conecte seu celular para enviar arquivos. |
| Conversa vazia | Send a link, a note or a code to yourself. | Mande um link, um recado ou um código para você. |
| Estado | Connected | Conectado |
| Estado | Out of reach | Fora de alcance |
| Estado, iPhone | Open the app on it to send | Abra o app nele para enviar |
| App, PC ausente | Not on this network | Não está nesta rede |

### Parear

| Onde | English | Português |
|---|---|---|
| Por link | Connect to {}? | Conectar a {}? |
| Comparar | Is the number the same on both? | O número é o mesmo nos dois? |
| Botões | Yes, it's the same / No | Sim, é o mesmo / Não |
| Sucesso | {} is connected | {} conectado |
| De quem é | Whose device is this? | De quem é este aparelho? |
| Botões | Mine / Someone else's | Meu / De outra pessoa |
| Explicação | Your own devices send files without asking. | Os seus aparelhos enviam arquivos sem perguntar. |
| Esquecer | Forget {}? You will need to connect it again, and the messages on this computer will be deleted. | Esquecer {}? Será preciso conectar de novo, e as mensagens neste computador serão apagadas. |

### Erros ao conectar

| Id | English | Português |
|---|---|---|
| `sem-wifi` | Your phone is not on Wi-Fi. Turn it on and connect to the same network as the computer. | O celular está sem Wi-Fi. Ligue e conecte à mesma rede do computador. |
| `rede` | Your phone can't reach the computer. Connect the phone to the "{}" Wi-Fi and try again. | O celular não alcança o computador. Conecte o celular ao Wi-Fi "{}" e tente de novo. |
| `isolada` | Guest networks often keep devices apart. Turn on your phone's hotspot, connect the computer to it and try again. | Redes de convidados costumam separar os aparelhos. Ligue o roteador do celular, conecte o computador a ele e tente de novo. |
| `vpn` | A VPN may be blocking the connection. Pause it and try again. | Uma VPN pode estar bloqueando a conexão. Pause a VPN e tente de novo. |
| `rede-local` | Allow Local Network access so the app can find your computer. | Permita o acesso à Rede Local para o app encontrar o computador. |
| `camera` | Allow the camera to scan the code, or use a code instead. | Permita a câmera para ler o código, ou use o código de números. |
| `qr-vencido` | This code has expired. Scan the new one on the computer screen. | Este código venceu. Leia o novo na tela do computador. |
| `qr-outro` | This is not a KalangOS code. | Este não é um código do KalangOS. |
| `diferente` | The numbers don't match, so nothing was connected. Try again on a network you trust. | Os números não são iguais, então nada foi conectado. Tente de novo numa rede de confiança. |
| `pc-fechado` | Open Settings > Devices on the computer, then try again. | Abra Configurações > Dispositivos no computador e tente de novo. |
| `desfeito` | {} no longer recognizes this device. Connect them again. | {} não reconhece mais este aparelho. Conecte os dois de novo. |
| `versao` | Update KalangOS Link and KalangOS to connect. | Atualize o KalangOS Link e o KalangOS para conectar. |
| `firewall` | The firewall is blocking your devices. | O firewall está bloqueando os seus aparelhos. |
| `servico` | Devices could not start. Turn it off and on again. | Não foi possível iniciar os Dispositivos. Desligue e ligue de novo. |

`rede` vem primeiro; `isolada` aparece se falhar de novo na mesma tentativa.
`firewall` tem o botão "Allow on the local network" / "Permitir na rede local".

### Arquivos e mensagens

| Id | English | Português |
|---|---|---|
| Ação do Thunar | Send to a device | Enviar para um aparelho |
| Pedido | {} wants to send {} | {} quer enviar {} |
| Botões | Accept / Decline | Aceitar / Recusar |
| Recebido | {} files from {} | {} arquivos de {} |
| Botões | Open folder / Open / Copy / Open link | Abrir pasta / Abrir / Copiar / Abrir link |
| Enviando | Sending to {} | Enviando para {} |
| Enviado | Sent to {} | Enviado para {} |
| `fila` | {} is out of reach. The files will be sent when it connects. | {} está fora de alcance. Os arquivos serão enviados quando ele se conectar. |
| `fila-iphone` | Open KalangOS Link on {} to receive it. | Abra o KalangOS Link em {} para receber. |
| `fila-venceu` | {} did not connect in 24 hours. The files were not sent. | {} não se conectou em 24 horas. Os arquivos não foram enviados. |
| `recusado` | {} declined the files. | {} recusou os arquivos. |
| `sem-resposta` | {} did not answer. | {} não respondeu. |
| `bloqueado` | The computer is locked. Unlock it and send again. | O computador está bloqueado. Desbloqueie e envie de novo. |
| `espaco` | Not enough space on {}. It needs {} more. | Não há espaço em {}. Faltam {}. |
| `caiu` | The connection was lost. {} of {} files arrived. | A conexão caiu. Chegaram {} de {} arquivos. |
| `sumiu` | {} was moved or deleted before it was sent. | {} foi movido ou apagado antes do envio. |
| `pasta` | Folders can't be sent yet. Compress the folder and send the file. | Ainda não dá para enviar pastas. Compacte a pasta e envie o arquivo. |
| `msg-fila` | Will be sent when {} connects | Será enviada quando {} se conectar |

### Notificações e acesso remoto

| Id | English | Português |
|---|---|---|
| Chave | Phone notifications | Notificações do celular |
| Explicação no app | Your phone's notifications will appear on {}. You choose which apps. They go straight to the computer and are not stored. | As notificações do celular vão aparecer em {}. Você escolhe os apps. Elas vão direto para o computador e não ficam guardadas. |
| `falta-permissao` | Finish on your phone: allow KalangOS Link to read notifications. | Termine no celular: permita que o KalangOS Link leia as notificações. |
| `iphone` | iPhone does not let apps read notifications from other apps. | O iPhone não deixa um app ler as notificações dos outros. |
| `oculta` | Sensitive content hidden by Android | Conteúdo sensível oculto pelo Android |
| Pedido | {} wants to see your screen | {} quer ver sua tela |
| Aviso do pedido | Everything on your screen will be visible until you stop. | Tudo na sua tela ficará visível até você parar. |
| Botões | View only / View and control / Decline | Só ver / Ver e controlar / Recusar |
| Faixa | {} is viewing your screen | {} está vendo sua tela |
| Faixa | {} is controlling your screen | {} está controlando a tela |
| Botão, dica | Stop · Super+Esc | Parar · Super+Esc |
| Fim | Remote access ended · {} | O acesso remoto terminou · {} |
| `remoto-desligado` | On the computer, open Settings > Devices, choose this device and turn on "Can ask to see the screen". | No computador, abra Configurações > Dispositivos, escolha este aparelho e ligue "Pode pedir para ver a tela". |
| `remoto-recusado` | {} did not allow access. | {} não permitiu o acesso. |
| `remoto-parou` | Access was stopped on the computer. | O acesso foi encerrado no computador. |

---

## 7. Acessibilidade e o que fica para depois

### Acessibilidade

- O shell ainda não usa nenhuma propriedade `accessible-*`. As telas novas já
  nascem com `accessible-role` e `accessible-label` em tudo que se clica; ícone
  sem texto sempre tem rótulo.
- Tudo pelo teclado: Tab com contorno de foco visível, Enter, setas nas listas,
  Esc fecha ou volta. Os balões não recebem teclado: todo pedido também aparece na
  lista de notificações e na página do aparelho, onde é respondido pelo teclado.
- O QR nunca é o único caminho: o código de 6 números é lido dígito por dígito
  pelo leitor de tela e tem 32 px ou mais.
- Estado sempre em texto; a cor só reforça. Contraste mínimo de 4,5:1 nos três temas.
- Alvos de 44 px no app e 36 px no PC. O app respeita o tamanho de fonte do
  sistema até 200% sem cortar texto.
- `Theme.reduce-motion` desliga a transição do QR e da barra de progresso.
- Nenhum prazo menor que 60 s para decidir algo.

### Para depois

| O quê | Por quê |
|---|---|
| Pastas | o protocolo só leva arquivos soltos |
| Retomar envio interrompido | precisa de deslocamento no protocolo; hoje recomeça |
| Responder à notificação do celular pelo PC | precisa de campo de texto fora do balão |
| Área de transferência compartilhada | o Android não deixa ler em segundo plano; senha copiada vazaria sem querer |
| Ver e controlar o Android pelo PC | captura e acessibilidade pedem permissões fortes e revisão das lojas |
| Notificações do Windows no PC | possível com o app empacotado (MSIX); menos útil que as do celular |
| Ver a tela do iPhone no PC | possível só para ver, iniciado no iPhone a cada vez; controlar não é |
| Acesso ao PC sem ninguém na frente, e pela internet | risco maior; precisa de desenho próprio |
| Notificações do iPhone | há um caminho **fora do app**, por Bluetooth (serviço ANCS da Apple, falado pelo próprio PC); não validado, não prometer |
| Arrastar do Thunar | depende de o winit receber arquivos no Wayland |
| Câmera, chamadas, SMS | fora do pedido atual |

---

## 8. O que o protocolo precisa ganhar (`link/src`)

Por ordem de impacto. Os quatro primeiros são necessários para a E1.

1. **Sessão nos dois sentidos, com pedidos numerados** (`node.rs`, `message.rs`).
   Hoje só quem ligou pede e um pedido segura a conexão. O iPhone não atende
   ligações em segundo plano, então ele liga e o PC tem de poder enviar por essa
   conexão. Sem isso, uma mensagem ou o "parar" espera um vídeo terminar.
   Precisa também de um sinal de vida: a sessão ociosa cai em 300 s.
2. **Pareamento por QR** (`pairing.rs`). O QR leva chave pública, segredo de uso
   único, endereços, porta, nome do PC e da rede. O celular confere a chave no
   aperto de mão e só então manda o segredo; isso prova os dois lados e dispensa
   os 6 números, que continuam como alternativa.
3. **Modo de pareamento** (`Node`). Hoje qualquer desconhecido na rede faz
   aparecer um pedido a qualquer hora. Recusar `Intent::Pair` fora do modo.
4. **Cancelar, recusar com motivo e falha visível** (`transfer.rs`, `Handler`).
   Motivos: a pessoa recusou, venceu, bloqueado, sem espaço, ocupado. O `Handler`
   precisa de progresso no recebimento e de aviso de falha com o que já chegou:
   hoje só há `received`, no sucesso.
5. **`Peer` com mais dados** (`peers.rs`): meu ou de outra pessoa (local, nunca
   informado pelo outro lado), data, último contato, últimos endereços, apelido.
6. **Plataforma e capacidades** no `Hello`/`Welcome`: `DeviceKind` não separa
   Android de iPhone, e a interface mostra só o que o aparelho faz. Bateria também.
7. **Id nas mensagens de texto**, para reenviar da fila sem duplicar, e um aviso
   de "esqueci você" ao desfazer o pareamento.
8. **Notificações (E2):** publicar, atualizar, remover e dispensar, com chave,
   app, ícone pequeno, título e texto.
9. **Acesso remoto (E3):** pedir, permitir (ver ou controlar) e parar, com o
   "parar" na frente do vídeo.

Em volta do protocolo:

- **Anúncio na rede:** fora do modo de pareamento, anunciar só o identificador,
  sem o nome do PC. Os pareados já sabem o nome.
- **Porta:** 28740 fixa falha com duas sessões abertas (Trocar de usuário). Usar
  a primeira livre de 28740 a 28747; o anúncio e o QR já levam a porta.
- **Firewall sem senha:** script próprio, `kalango-dispositivos-porta ligar|desligar`,
  que só mexe nessa faixa e só para a rede local, com política própria que permite
  a sessão ativa. A de `org.kalango.firewall` pede senha e deve continuar assim. A
  regra entra **antes** de a porta abrir, ou `src/shell/firewall.rs` pergunta
  "Permitir / Manter bloqueado".
- **Serviço:** só roda com um aparelho pareado ou com a página aberta. Quem nunca
  usou não tem porta aberta nem anúncio.
