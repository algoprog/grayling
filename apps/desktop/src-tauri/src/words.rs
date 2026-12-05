//! The words of the tray and the problems, in the languages of the app (English, German, Spanish, French, Brazilian Portuguese, Greek,
//! Japanese, Chinese). The keys are the English sentences, as in the pages' dictionaries; a sentence that has no translation is English.
//! `{n}` and `{name}` are filled in by [`fill`].

/// The language codes, in the order of the columns below.
const LANGS: [&str; 7] = ["de", "es", "fr", "pt", "el", "ja", "zh"];

#[rustfmt::skip]
const TABLE: &[(&str, [&str; 7])] = &[
    ("Suggestions on", ["Vorschläge an", "Sugerencias activadas", "Suggestions activées", "Sugestões ativadas", "Προτάσεις ενεργές", "候補を表示", "显示建议"]),
    ("Improve the last sentence", ["Letzten Satz verbessern", "Mejorar la última frase", "Améliorer la dernière phrase", "Melhorar a última frase", "Βελτίωση της τελευταίας πρότασης", "直前の文を改善", "改进上一句"]),
    ("Pause for an hour", ["Eine Stunde pausieren", "Pausar una hora", "Pause d'une heure", "Pausar por uma hora", "Παύση για μία ώρα", "1時間停止", "暂停一小时"]),
    ("Pause until tomorrow", ["Bis morgen pausieren", "Pausar hasta mañana", "Pause jusqu'à demain", "Pausar até amanhã", "Παύση μέχρι αύριο", "明日まで停止", "暂停到明天"]),
    ("Turn suggestions on", ["Vorschläge einschalten", "Activar las sugerencias", "Réactiver les suggestions", "Ativar as sugestões", "Ενεργοποίηση προτάσεων", "候補を再開", "恢复建议"]),
    ("Leave out {name}", ["{name} auslassen", "Excluir {name}", "Ignorer {name}", "Ignorar {name}", "Εξαίρεση του {name}", "{name} を除外", "不在 {name} 中使用"]),
    ("Let {name} in again", ["{name} wieder zulassen", "Volver a incluir {name}", "Réactiver pour {name}", "Voltar a usar em {name}", "Επαναφορά του {name}", "{name} を再び対象にする", "重新在 {name} 中使用"]),
    ("Keystrokes saved today: {n}", ["Heute gesparte Tastenanschläge: {n}", "Pulsaciones ahorradas hoy: {n}", "Frappes économisées aujourd'hui : {n}", "Toques economizados hoje: {n}", "Πλήκτρα που γλιτώσατε σήμερα: {n}", "今日節約したキー入力: {n}", "今天节省的按键：{n}"]),
    ("Settings…", ["Einstellungen …", "Ajustes…", "Réglages…", "Ajustes…", "Ρυθμίσεις…", "設定…", "设置…"]),
    ("Quit Grayling", ["Grayling beenden", "Salir de Grayling", "Quitter Grayling", "Sair do Grayling", "Έξοδος από το Grayling", "Grayling を終了", "退出 Grayling"]),
    ("Suggestions are on", ["Vorschläge sind an", "Las sugerencias están activadas", "Les suggestions sont activées", "As sugestões estão ativadas", "Οι προτάσεις είναι ενεργές", "候補は有効です", "建议已开启"]),
    ("Suggestions are off", ["Vorschläge sind aus", "Las sugerencias están desactivadas", "Les suggestions sont désactivées", "As sugestões estão desativadas", "Οι προτάσεις είναι ανενεργές", "候補は無効です", "建议已关闭"]),
    ("Paused until you turn it on", ["Pausiert, bis du es einschaltest", "En pausa hasta que lo actives", "En pause jusqu'à ce que vous la réactiviez", "Em pausa até você ativar", "Σε παύση μέχρι να το ενεργοποιήσετε", "再開するまで停止中", "已暂停，直到你重新开启"]),
    ("Paused: {n} min left", ["Pausiert: noch {n} Min.", "En pausa: quedan {n} min", "En pause : {n} min restantes", "Em pausa: faltam {n} min", "Σε παύση: απομένουν {n} λ.", "停止中: 残り {n} 分", "已暂停：还剩 {n} 分钟"]),
    ("Paused: {n} h left", ["Pausiert: noch {n} Std.", "En pausa: quedan {n} h", "En pause : {n} h restantes", "Em pausa: faltam {n} h", "Σε παύση: απομένουν {n} ώ.", "停止中: 残り {n} 時間", "已暂停：还剩 {n} 小时"]),
    ("Getting ready…", ["Wird vorbereitet …", "Preparando…", "Préparation…", "Preparando…", "Προετοιμασία…", "準備中…", "正在准备…"]),
    ("Starting…", ["Startet …", "Iniciando…", "Démarrage…", "Iniciando…", "Εκκίνηση…", "起動中…", "正在启动…"]),
    ("Learning how you write…", ["Lernt, wie du schreibst …", "Aprendiendo cómo escribes…", "Apprend votre façon d'écrire…", "Aprendendo como você escreve…", "Μαθαίνει πώς γράφετε…", "あなたの書き方を学習中…", "正在学习你的写作习惯…"]),
    ("Finish setting up Grayling", ["Einrichtung von Grayling abschließen", "Termina de configurar Grayling", "Terminez la configuration de Grayling", "Conclua a configuração do Grayling", "Ολοκληρώστε τη ρύθμιση του Grayling", "Grayling の設定を完了してください", "请完成 Grayling 的设置"]),
    ("Something went wrong with the engine", ["Mit der Engine ist etwas schiefgelaufen", "Algo ha fallado en el motor", "Un problème est survenu avec le moteur", "Algo deu errado com o mecanismo", "Κάτι πήγε στραβά με τη μηχανή", "エンジンで問題が発生しました", "引擎出了问题"]),
    ("Grayling needs your permission to read the text box you type in. Open Settings to give it.", ["Grayling braucht deine Erlaubnis, das Textfeld zu lesen, in dem du schreibst. Öffne die Einstellungen, um sie zu erteilen.", "Grayling necesita tu permiso para leer el cuadro de texto en el que escribes. Abre los ajustes para darlo.", "Grayling a besoin de votre autorisation pour lire la zone de texte où vous écrivez. Ouvrez les réglages pour l'accorder.", "O Grayling precisa da sua permissão para ler a caixa de texto em que você digita. Abra os ajustes para conceder.", "Το Grayling χρειάζεται την άδειά σας για να διαβάζει το πεδίο κειμένου όπου πληκτρολογείτε. Ανοίξτε τις ρυθμίσεις για να την δώσετε.", "入力中のテキストボックスを読み取るには許可が必要です。設定を開いて許可してください。", "Grayling 需要你的许可才能读取你正在输入的文本框。打开设置来授予许可。"]),
    ("Grayling's input source is not set up yet. Open Settings to set it up.", ["Die Eingabequelle von Grayling ist noch nicht eingerichtet. Öffne die Einstellungen, um sie einzurichten.", "La fuente de entrada de Grayling aún no está configurada. Abre los ajustes para configurarla.", "La source de saisie de Grayling n'est pas encore configurée. Ouvrez les réglages pour la configurer.", "A fonte de entrada do Grayling ainda não foi configurada. Abra os ajustes para configurá-la.", "Η πηγή εισαγωγής του Grayling δεν έχει ρυθμιστεί ακόμη. Ανοίξτε τις ρυθμίσεις για να τη ρυθμίσετε.", "Grayling の入力ソースはまだ設定されていません。設定を開いて設定してください。", "Grayling 的输入源尚未设置。打开设置来进行设置。"]),
    ("Grayling's engine is not running.", ["Die Engine von Grayling läuft nicht.", "El motor de Grayling no está en marcha.", "Le moteur de Grayling ne tourne pas.", "O mecanismo do Grayling não está em execução.", "Η μηχανή του Grayling δεν εκτελείται.", "Grayling のエンジンが動いていません。", "Grayling 的引擎没有运行。"]),
    ("Suggestions stopped and could not start again. Quit Grayling and open it again.", ["Die Vorschläge haben angehalten und ließen sich nicht neu starten. Beende Grayling und öffne es erneut.", "Las sugerencias se detuvieron y no pudieron reiniciarse. Cierra Grayling y ábrelo de nuevo.", "Les suggestions se sont arrêtées et n'ont pas pu redémarrer. Quittez Grayling puis rouvrez-le.", "As sugestões pararam e não puderam reiniciar. Saia do Grayling e abra-o de novo.", "Οι προτάσεις σταμάτησαν και δεν ξεκίνησαν ξανά. Κλείστε το Grayling και ανοίξτε το ξανά.", "候補が停止し、再開できませんでした。Grayling を終了してもう一度開いてください。", "建议已停止且无法重新启动。请退出 Grayling 后再打开。"]),
    ("Another program is using the {name} key, so Grayling cannot take suggestions with it. Close that program, or choose another key in Settings.", ["Ein anderes Programm belegt die Taste {name}, deshalb kann Grayling Vorschläge damit nicht übernehmen. Schließe dieses Programm oder wähle in den Einstellungen eine andere Taste.", "Otro programa usa la tecla {name}, así que Grayling no puede aceptar sugerencias con ella. Cierra ese programa o elige otra tecla en los ajustes.", "Un autre programme utilise la touche {name} : Grayling ne peut pas l'utiliser pour accepter une suggestion. Fermez ce programme ou choisissez une autre touche dans les réglages.", "Outro programa está usando a tecla {name}, então o Grayling não pode aceitar sugestões com ela. Feche esse programa ou escolha outra tecla nos ajustes.", "Ένα άλλο πρόγραμμα χρησιμοποιεί το πλήκτρο {name}, οπότε το Grayling δεν μπορεί να δέχεται προτάσεις με αυτό. Κλείστε το πρόγραμμα ή επιλέξτε άλλο πλήκτρο στις ρυθμίσεις.", "別のプログラムが {name} キーを使っているため、Grayling はこのキーで候補を取り込めません。そのプログラムを閉じるか、設定で別のキーを選んでください。", "另一个程序正在使用 {name} 键，所以 Grayling 无法用它接受建议。请关闭该程序，或在设置中选择其他按键。"]),
    ("{name} runs as administrator, so Windows does not let Grayling read it. Leave it out, or run Grayling as administrator too.", ["{name} läuft als Administrator, deshalb lässt Windows nicht zu, dass Grayling es liest. Lasse es aus oder starte Grayling ebenfalls als Administrator.", "{name} se ejecuta como administrador, así que Windows no deja que Grayling lo lea. Exclúyelo o ejecuta Grayling también como administrador.", "{name} s'exécute en tant qu'administrateur : Windows ne laisse pas Grayling le lire. Ignorez-le ou lancez Grayling aussi en administrateur.", "{name} é executado como administrador, então o Windows não deixa o Grayling lê-lo. Ignore-o ou execute o Grayling também como administrador.", "Το {name} εκτελείται ως διαχειριστής, οπότε τα Windows δεν επιτρέπουν στο Grayling να το διαβάσει. Εξαιρέστε το ή εκτελέστε και το Grayling ως διαχειριστής.", "{name} は管理者として動作しているため、Windows は Grayling による読み取りを許可しません。除外するか、Grayling も管理者として実行してください。", "{name} 以管理员身份运行，所以 Windows 不允许 Grayling 读取它。请将其排除，或同样以管理员身份运行 Grayling。"]),
    ("Grayling cannot read the sign-in, permission and lock screens. That is on purpose.", ["Grayling kann Anmelde-, Berechtigungs- und Sperrbildschirme nicht lesen. Das ist Absicht.", "Grayling no puede leer las pantallas de inicio de sesión, permisos y bloqueo. Es a propósito.", "Grayling ne peut pas lire les écrans de connexion, d'autorisation et de verrouillage. C'est voulu.", "O Grayling não consegue ler as telas de login, permissão e bloqueio. É de propósito.", "Το Grayling δεν μπορεί να διαβάσει τις οθόνες σύνδεσης, αδειών και κλειδώματος. Είναι σκόπιμο.", "Grayling はサインイン、許可、ロック画面を読み取れません。これは意図した動作です。", "Grayling 无法读取登录、授权和锁屏界面。这是有意为之。"]),
    ("Windows' accessibility service did not start, so Grayling cannot read text boxes. Restarting the computer usually fixes it.", ["Der Bedienungshilfen-Dienst von Windows wurde nicht gestartet, deshalb kann Grayling keine Textfelder lesen. Meist hilft ein Neustart.", "El servicio de accesibilidad de Windows no se inició, así que Grayling no puede leer cuadros de texto. Reiniciar el equipo suele solucionarlo.", "Le service d'accessibilité de Windows n'a pas démarré : Grayling ne peut pas lire les zones de texte. Redémarrer l'ordinateur règle souvent le problème.", "O serviço de acessibilidade do Windows não iniciou, então o Grayling não consegue ler caixas de texto. Reiniciar o computador costuma resolver.", "Η υπηρεσία προσβασιμότητας των Windows δεν ξεκίνησε, οπότε το Grayling δεν μπορεί να διαβάσει πεδία κειμένου. Συνήθως λύνεται με επανεκκίνηση.", "Windows のアクセシビリティサービスが起動しなかったため、Grayling はテキストボックスを読み取れません。多くの場合、再起動で直ります。", "Windows 的辅助功能服务没有启动，所以 Grayling 无法读取文本框。重启电脑通常可以解决。"]),
    ("Grayling cannot draw its grey words on this computer.", ["Grayling kann seine grauen Wörter auf diesem Computer nicht zeichnen.", "Grayling no puede dibujar sus palabras grises en este equipo.", "Grayling ne peut pas afficher ses mots gris sur cet ordinateur.", "O Grayling não consegue desenhar as palavras cinzas neste computador.", "Το Grayling δεν μπορεί να σχεδιάσει τις γκρίζες λέξεις του σε αυτόν τον υπολογιστή.", "このコンピュータでは Grayling が灰色の単語を表示できません。", "Grayling 无法在这台电脑上显示灰色文字。"]),
    ("{name} is not answering, so Grayling waits for it.", ["{name} antwortet nicht, deshalb wartet Grayling darauf.", "{name} no responde, así que Grayling lo espera.", "{name} ne répond pas : Grayling l'attend.", "{name} não está respondendo, então o Grayling espera por ele.", "Το {name} δεν ανταποκρίνεται, οπότε το Grayling το περιμένει.", "{name} が応答しないため、Grayling は待機しています。", "{name} 没有响应，Grayling 正在等待它。"]),
    ("Grayling could not be set up to start at sign-in.", ["Grayling konnte nicht für den Start bei der Anmeldung eingerichtet werden.", "No se pudo configurar Grayling para iniciarse al iniciar sesión.", "Grayling n'a pas pu être configuré pour démarrer à l'ouverture de session.", "Não foi possível configurar o Grayling para iniciar no login.", "Δεν ήταν δυνατή η ρύθμιση του Grayling για εκκίνηση κατά τη σύνδεση.", "サインイン時に起動する設定ができませんでした。", "无法将 Grayling 设置为登录时启动。"]),
    ("IBus is not running. Install and start IBus, then open Settings again.", ["IBus läuft nicht. Installiere und starte IBus und öffne dann die Einstellungen erneut.", "IBus no está en marcha. Instala e inicia IBus y vuelve a abrir los ajustes.", "IBus ne tourne pas. Installez et lancez IBus, puis rouvrez les réglages.", "O IBus não está em execução. Instale e inicie o IBus e abra os ajustes de novo.", "Το IBus δεν εκτελείται. Εγκαταστήστε και ξεκινήστε το IBus και ανοίξτε ξανά τις ρυθμίσεις.", "IBus が動いていません。IBus をインストールして起動してから、もう一度設定を開いてください。", "IBus 没有运行。请安装并启动 IBus，然后再次打开设置。"]),
    ("Log out and in again to finish setting up the input source.", ["Melde dich ab und wieder an, um die Eingabequelle fertig einzurichten.", "Cierra la sesión y vuelve a entrar para terminar de configurar la fuente de entrada.", "Fermez la session et rouvrez-la pour terminer la configuration de la source de saisie.", "Saia da sessão e entre de novo para concluir a configuração da fonte de entrada.", "Αποσυνδεθείτε και συνδεθείτε ξανά για να ολοκληρωθεί η ρύθμιση της πηγής εισαγωγής.", "入力ソースの設定を完了するには、いったんログアウトして再度ログインしてください。", "请注销后重新登录，以完成输入源的设置。"]),
    ("Add Grayling as an input source in your desktop's settings, then switch to it.", ["Füge Grayling in den Einstellungen deines Desktops als Eingabequelle hinzu und wechsle dann dazu.", "Añade Grayling como fuente de entrada en los ajustes de tu escritorio y cámbiate a ella.", "Ajoutez Grayling comme source de saisie dans les réglages de votre bureau, puis passez dessus.", "Adicione o Grayling como fonte de entrada nos ajustes da sua área de trabalho e mude para ela.", "Προσθέστε το Grayling ως πηγή εισαγωγής στις ρυθμίσεις του επιτραπέζιου περιβάλλοντος και μεταβείτε σε αυτήν.", "デスクトップの設定で Grayling を入力ソースとして追加し、切り替えてください。", "请在桌面设置中将 Grayling 添加为输入源，然后切换到它。"]),
    ("On Plasma with Wayland, choose IBus Wayland in System Settings ▸ Keyboard ▸ Virtual Keyboard, then add Grayling in ibus-setup (Input Method ▸ Add ▸ Other ▸ Grayling).", ["Wähle unter Plasma mit Wayland in den Systemeinstellungen ▸ Tastatur ▸ Virtuelle Tastatur den Eintrag IBus Wayland und füge Grayling dann in ibus-setup hinzu (Eingabemethode ▸ Hinzufügen ▸ Andere ▸ Grayling).", "En Plasma con Wayland, elige IBus Wayland en Preferencias del sistema ▸ Teclado ▸ Teclado virtual y luego añade Grayling en ibus-setup (Método de entrada ▸ Añadir ▸ Otros ▸ Grayling).", "Sous Plasma avec Wayland, choisissez IBus Wayland dans Paramètres système ▸ Clavier ▸ Clavier virtuel, puis ajoutez Grayling dans ibus-setup (Méthode de saisie ▸ Ajouter ▸ Autre ▸ Grayling).", "No Plasma com Wayland, escolha IBus Wayland em Configurações do Sistema ▸ Teclado ▸ Teclado virtual e depois adicione o Grayling no ibus-setup (Método de entrada ▸ Adicionar ▸ Outro ▸ Grayling).", "Στο Plasma με Wayland, επιλέξτε IBus Wayland στις Ρυθμίσεις συστήματος ▸ Πληκτρολόγιο ▸ Εικονικό πληκτρολόγιο και έπειτα προσθέστε το Grayling στο ibus-setup (Μέθοδος εισαγωγής ▸ Προσθήκη ▸ Άλλο ▸ Grayling).", "WaylandのPlasmaでは、システム設定 ▸ キーボード ▸ 仮想キーボードで「IBus Wayland」を選び、ibus-setup（入力メソッド ▸ 追加 ▸ その他 ▸ Grayling）でGraylingを追加してください。", "在使用 Wayland 的 Plasma 上，请在系统设置 ▸ 键盘 ▸ 虚拟键盘中选择“IBus Wayland”，然后在 ibus-setup 中添加 Grayling（输入法 ▸ 添加 ▸ 其他 ▸ Grayling）。"]),
    ("Switch to the Grayling input source to use it.", ["Wechsle zur Eingabequelle Grayling, um sie zu nutzen.", "Cambia a la fuente de entrada Grayling para usarla.", "Passez à la source de saisie Grayling pour l'utiliser.", "Mude para a fonte de entrada Grayling para usá-la.", "Μεταβείτε στην πηγή εισαγωγής Grayling για να τη χρησιμοποιήσετε.", "使うには、入力ソースを Grayling に切り替えてください。", "切换到 Grayling 输入源即可使用。"]),
    ("The input source could not be set up. Try again, or install Grayling from its package.", ["Die Eingabequelle konnte nicht eingerichtet werden. Versuche es erneut oder installiere Grayling aus dem Paket.", "No se pudo configurar la fuente de entrada. Inténtalo de nuevo o instala Grayling desde su paquete.", "La source de saisie n'a pas pu être configurée. Réessayez ou installez Grayling depuis son paquet.", "Não foi possível configurar a fonte de entrada. Tente de novo ou instale o Grayling a partir do pacote.", "Δεν ήταν δυνατή η ρύθμιση της πηγής εισαγωγής. Δοκιμάστε ξανά ή εγκαταστήστε το Grayling από το πακέτο του.", "入力ソースを設定できませんでした。もう一度試すか、パッケージから Grayling をインストールしてください。", "无法设置输入源。请重试，或通过软件包安装 Grayling。"]),
    ("Leave out the program in front", ["Das vorderste Programm auslassen", "Excluir el programa en primer plano", "Ignorer le programme au premier plan", "Ignorar o programa em primeiro plano", "Εξαίρεση του προγράμματος στο προσκήνιο", "前面のプログラムを除外", "不在最前面的程序中使用"]),
    ("Quiet while a screen reader is on", ["Leise, solange ein Screenreader läuft", "En silencio mientras hay un lector de pantalla activo", "Silencieux tant qu'un lecteur d'écran est actif", "Em silêncio enquanto um leitor de tela estiver ativo", "Σιωπηλό όσο είναι ενεργό ένα πρόγραμμα ανάγνωσης οθόνης", "スクリーンリーダーの使用中は静かにしています", "屏幕阅读器运行时保持安静"]),
    // What a screen reader is told: the word and the key, or the right word for the wrong one (docs/accessibility.md).
    ("{word}, {key}", ["{word}, {key}", "{word}, {key}", "{word}, {key}", "{word}, {key}", "{word}, {key}", "{word}、{key}", "{word}，{key}"]),
    ("Corrected: {text}, {key}", ["Korrigiert: {text}, {key}", "Corregida: {text}, {key}", "Corrigée : {text}, {key}", "Corrigida: {text}, {key}", "Διορθωμένη: {text}, {key}", "修正後: {text}、{key}", "已更正：{text}，{key}"]),
    ("Reworded: {text}, {key}", ["Umformuliert: {text}, {key}", "Reformulada: {text}, {key}", "Reformulée : {text}, {key}", "Reformulada: {text}, {key}", "Αναδιατυπωμένη: {text}, {key}", "言い換え: {text}、{key}", "已改写：{text}，{key}"]),
    ("{word}, for {typed}, {key}", ["{word}, statt {typed}, {key}", "{word}, en vez de {typed}, {key}", "{word}, à la place de {typed}, {key}", "{word}, no lugar de {typed}, {key}", "{word}, αντί για {typed}, {key}", "{word}、{typed} の代わりに、{key}", "{word}，替代 {typed}，{key}"]),
    ("{word}, for {typed}", ["{word}, statt {typed}", "{word}, en vez de {typed}", "{word}, à la place de {typed}", "{word}, no lugar de {typed}", "{word}, αντί για {typed}", "{word}、{typed} の代わりに", "{word}，替代 {typed}"]),
    ("Tab", ["Tab", "Tab", "Tab", "Tab", "Tab", "Tab", "Tab"]),
    ("Right arrow", ["Pfeil nach rechts", "Flecha derecha", "Flèche droite", "Seta para a direita", "Δεξί βέλος", "右矢印", "向右箭头"]),
    ("Control Space", ["Strg+Leertaste", "Control más espacio", "Contrôle plus espace", "Control mais espaço", "Ctrl+Διάστημα", "Control+スペース", "Ctrl+空格"]),
];

/// The sentence in the language (`lang` is a code such as `de`, `pt-BR` or `zh-Hans`; "" and unknown ones give English).
pub fn t(lang: &str, key: &str) -> String {
    let code = lang.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    let Some(col) = LANGS.iter().position(|l| *l == code) else { return key.to_string() };
    TABLE.iter().find(|(k, _)| *k == key).map_or_else(|| key.to_string(), |(_, v)| v[col].to_string())
}

/// `{n}` and `{name}` replaced.
pub fn fill(text: &str, name: &str, n: u64) -> String {
    text.replace("{name}", name).replace("{n}", &n.to_string())
}

/// What a screen reader is told for a suggestion, in the language of the app: the whole word and the key ("questions, Tab"), or for a word
/// typed wrong the right one and the wrong one ("definitely, for definately, Tab").
pub fn spoken(lang: &str, s: &grayling_app::Spoken) -> String {
    use grayling_app::Spoken;
    use grayling_app::settings::Accept;
    let key = |k: Accept| {
        t(
            lang,
            match k {
                Accept::Tab => "Tab",
                Accept::Right => "Right arrow",
                Accept::CtrlSpace => "Control Space",
            },
        )
    };
    match s {
        Spoken::Word { word, key: k } => t(lang, "{word}, {key}").replace("{word}", word).replace("{key}", &key(*k)),
        Spoken::Fix { word, typed, key: Some(k) } => {
            t(lang, "{word}, for {typed}, {key}").replace("{word}", word).replace("{typed}", typed).replace("{key}", &key(*k))
        }
        Spoken::Fix { word, typed, key: None } => t(lang, "{word}, for {typed}").replace("{word}", word).replace("{typed}", typed),
        Spoken::Sentence { text, improve: false, key: k } => {
            t(lang, "Corrected: {text}, {key}").replace("{text}", text).replace("{key}", &key(*k))
        }
        Spoken::Sentence { text, improve: true, key: k } => {
            t(lang, "Reworded: {text}, {key}").replace("{text}", text).replace("{key}", &key(*k))
        }
    }
}

/// The language to speak: the person's setting, else the system's.
pub fn language(setting: &str) -> String {
    if setting.is_empty() { sys_locale::get_locale().unwrap_or_default() } else { setting.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sentence_is_there_in_every_language() {
        for (key, cols) in TABLE {
            for (i, c) in cols.iter().enumerate() {
                assert!(!c.is_empty(), "{key} in {}", LANGS[i]);
                assert_eq!(key.contains("{n}"), c.contains("{n}"), "{key} in {}: {{n}}", LANGS[i]);
                assert_eq!(key.contains("{name}"), c.contains("{name}"), "{key} in {}: {{name}}", LANGS[i]);
                for hole in ["{word}", "{typed}", "{key}", "{text}"] {
                    assert_eq!(key.contains(hole), c.contains(hole), "{key} in {}: {hole}", LANGS[i]);
                }
            }
        }
        let mut keys: Vec<_> = TABLE.iter().map(|(k, _)| *k).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), TABLE.len(), "a key twice");
    }

    #[test]
    fn what_a_screen_reader_is_told() {
        use grayling_app::Spoken;
        use grayling_app::settings::Accept;
        let w = Spoken::Word { word: "questions".into(), key: Accept::Tab };
        assert_eq!(spoken("", &w), "questions, Tab");
        assert_eq!(spoken("de", &w), "questions, Tab");
        assert_eq!(spoken("ja", &w), "questions、Tab");
        let f = Spoken::Fix { word: "definitely".into(), typed: "definately".into(), key: Some(Accept::Tab) };
        assert_eq!(spoken("", &f), "definitely, for definately, Tab");
        assert_eq!(spoken("de", &f), "definitely, statt definately, Tab");
        let r = Spoken::Word { word: "Welt".into(), key: Accept::Right };
        assert_eq!(spoken("de", &r), "Welt, Pfeil nach rechts");
        assert_eq!(spoken("", &r), "Welt, Right arrow");
        let sentence = Spoken::Sentence { text: "I received the letter.".into(), improve: false, key: Accept::Tab };
        assert_eq!(spoken("", &sentence), "Corrected: I received the letter., Tab");
        assert_eq!(spoken("de", &sentence), "Korrigiert: I received the letter., Tab");
        let reworded = Spoken::Sentence { text: "Thanks.".into(), improve: true, key: Accept::Right };
        assert_eq!(spoken("fr", &reworded), "Reformulée : Thanks., Flèche droite");
        let c = Spoken::Fix { word: "the".into(), typed: "teh".into(), key: None };
        assert_eq!(spoken("fr", &c), "the, à la place de teh");
        assert_eq!(spoken("", &c), "the, for teh");
    }

    #[test]
    fn languages_and_fallbacks() {
        assert_eq!(t("de-DE", "Settings…"), "Einstellungen …");
        assert_eq!(t("pt_BR", "Settings…"), "Ajustes…");
        assert_eq!(t("zh-Hans-CN", "Settings…"), "设置…");
        assert_eq!(t("", "Settings…"), "Settings…");
        assert_eq!(t("xx", "Settings…"), "Settings…");
        assert_eq!(t("de", "A sentence that is not in the table"), "A sentence that is not in the table");
        assert_eq!(fill("Paused: {n} min left", "", 5), "Paused: 5 min left");
    }
}
