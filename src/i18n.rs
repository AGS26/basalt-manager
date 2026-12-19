//! UI texts in Spanish and English.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lang {
    Es,
    En,
}

impl Lang {
    pub fn from_pref(pref: &str) -> Lang {
        match pref {
            "es" => Lang::Es,
            "en" => Lang::En,
            _ if crate::platform::system_is_spanish() => Lang::Es,
            _ => Lang::En,
        }
    }
}

/// Built-in explanation of the known options ("?" button). An option in the JSON with its own `help` replaces it.
/// Format: paragraphs and lines "• value: explanation".
pub fn option_help(lang: Lang, key: &str) -> &'static str {
    let es = lang == Lang::Es;
    match (key, es) {
        ("context", true) => "Máximo de tokens que caben en una conversación: lo que envías (mensajes, código, documentos) más la respuesta.\n\
            La memoria de la conversación (caché KV) crece con el contexto y sale de la misma VRAM que usan los expertos del modelo: un contexto más grande permite textos más largos, pero puede dejar menos expertos en la GPU y bajar la velocidad.\n\
            \n\
            • 32K: chat normal y preguntas cortas; deja la mayor parte de la VRAM al modelo.\n\
            • 64K: código y documentos medianos.\n\
            • 128K: proyectos grandes, agentes de código, PDFs largos.\n\
            • 256K o más: solo si de verdad lo necesitas y tu GPU va sobrada.\n\
            \n\
            Elige el menor que cubra tu uso habitual.",
        ("context", false) => "Most tokens a conversation can hold: what you send (messages, code, documents) plus the reply.\n\
            The conversation memory (KV cache) grows with the context and comes from the same VRAM the model's experts use: a bigger context allows longer texts but can leave fewer experts on the GPU and lower the speed.\n\
            \n\
            • 32K: normal chat and short questions; leaves most VRAM to the model.\n\
            • 64K: code and medium documents.\n\
            • 128K: big projects, coding agents, long PDFs.\n\
            • 256K or more: only if you really need it and your GPU has room to spare.\n\
            \n\
            Pick the smallest that covers your usual work.",
        ("kv", true) => "Formato en que se guarda la memoria de la conversación (caché KV). Menos bits = menos memoria, y esa memoria queda para el modelo o para más contexto.\n\
            \n\
            • int8: el que recomienda Basalt; buen equilibrio entre precisión y memoria.\n\
            • nvfp4: unos 40 % menos de memoria que int8, con una pérdida de precisión pequeña. Útil en GPUs con poca VRAM o con contextos largos.\n\
            • k8v4: claves en 8 bits y valores en 4; no está medido en todos los modelos.\n\
            • fp16: máxima precisión, el doble de memoria que int8.",
        ("kv", false) => "How the conversation memory (KV cache) is stored. Fewer bits = less memory, left for the model or for more context.\n\
            \n\
            • int8: Basalt's recommendation; a good balance of precision and memory.\n\
            • nvfp4: about 40 % less memory than int8 with a small precision loss. Useful on GPUs with little VRAM or with long contexts.\n\
            • k8v4: 8-bit keys and 4-bit values; not measured on every model.\n\
            • fp16: full precision, twice the memory of int8.",
        ("drafter", true) => "Decodificación especulativa: un modelo pequeño propone varios tokens y el modelo grande los comprueba de una vez. La respuesta es la misma; solo cambia la velocidad.\n\
            \n\
            • DFlash 2: el de serie; propone bloques largos y suele ser el más rápido si sobra VRAM.\n\
            • MTP: más ligero (aprox. medio GiB menos de VRAM). En GPUs justas de memoria deja más expertos en la GPU y puede salir más rápido.\n\
            • Sin drafter: sin especulación; solo para comparar o depurar.\n\
            \n\
            Muchos modelos traen uno solo: se usa ese o ninguno. Si hay dos y dudas, prueba los dos y quédate con el que dé más tok/s.",
        ("drafter", false) => "Speculative decoding: a small model proposes several tokens and the big model checks them at once. The answer is the same; only the speed changes.\n\
            \n\
            • DFlash 2: the default; drafts long blocks and is usually fastest when VRAM is plentiful.\n\
            • MTP: lighter (about half a GiB less VRAM). On GPUs short of memory it leaves more experts on the GPU and can end up faster.\n\
            • No drafter: no speculation; only to compare or debug.\n\
            \n\
            Many models have just one: it is that one or none. With two, if unsure, try both and keep the one with more tok/s.",
        ("port", true) => "Puerto TCP local en el que escucha Basalt (http://127.0.0.1:PUERTO).\n\
            Cámbialo solo si otro programa ya usa ese puerto. Los clientes (Claude Code, Open WebUI, scripts…) tienen que apuntar al mismo puerto.",
        ("port", false) => "Local TCP port Basalt listens on (http://127.0.0.1:PORT).\n\
            Change it only if another program already uses that port. Clients (Claude Code, Open WebUI, scripts…) must point to the same port.",
        ("vision", true) => "Entrada de imágenes (y de PDFs escaneados) para los modelos que la admiten.\n\
            \n\
            • dynamic: el lector de imágenes toma VRAM solo mientras lee una imagen; sin coste el resto del tiempo. La opción normal.\n\
            • off: sin imágenes; no gasta nada.\n\
            • cpu: sin VRAM, pero mucho más lento.",
        ("vision", false) => "Image input (and scanned PDFs) for models that support it.\n\
            \n\
            • dynamic: the image reader borrows VRAM only while it reads an image; no cost the rest of the time. The usual choice.\n\
            • off: no images; costs nothing.\n\
            • cpu: no VRAM, but much slower.",
        ("ple_io", true) => "Dónde se lee la tabla de n-gramas, en los modelos que la tienen (Qwen4-35B: unos 11 GB).\n\
            \n\
            • direct: del SSD, sin gastar RAM. Lo normal con un SSD.\n\
            • ram: entera en RAM; algo más rápido si te sobra memoria. Necesario con un disco mecánico.",
        ("ple_io", false) => "Where the n-gram table is read from, on models that have one (Qwen4-35B: about 11 GB).\n\
            \n\
            • direct: from the SSD, using no RAM. The usual choice with an SSD.\n\
            • ram: all of it in RAM; a bit faster if you have memory to spare. Needed with a hard disk.",
        ("vram_reserve", true) => "MiB de VRAM que se dejan libres en la GPU para trabajo temporal y otros programas.\n\
            Menos reserva deja sitio para más expertos, pero si te quedas corto el driver pagina la memoria de la GPU y todo va más lento. Mínimo: 256 en Windows y 128 en Linux.",
        ("vram_reserve", false) => "MiB of VRAM left free on the GPU for scratch work and other programs.\n\
            A smaller reserve makes room for more experts, but if it is too tight the driver pages GPU memory and everything slows down. Minimum: 256 on Windows and 128 on Linux.",
        ("ram_reserve", true) => "MiB de RAM que Basalt deja libres para el resto del sistema.\n\
            Súbelo si el equipo se queda sin memoria con otros programas abiertos; más expertos pasarán al SSD.",
        ("ram_reserve", false) => "MiB of RAM Basalt leaves free for the rest of the system.\n\
            Raise it if the computer runs out of memory with other programs open; more experts will move to the SSD.",
        ("resident_budget", true) => "Máximo de GiB de expertos en RAM. En auto, los que quepan; si la RAM va justa, los que dejan margen para responder.\n\
            Sirve para limitar lo que ocupa Basalt; los que no entren se leen del SSD, más lento.",
        ("resident_budget", false) => "Most GiB of experts kept in RAM. On auto, as many as fit; when RAM is tight, the ones that leave room to answer.\n\
            Use it to cap what Basalt takes; the ones left out are read from the SSD, which is slower.",
        ("checkpoint_pool", true) => "MiB de RAM para los puntos de control de las conversaciones, que evitan releer un texto ya leído.\n\
            En Windows esta memoria cuenta para el límite de memoria comprometida: 1024 ayuda si Basalt falla por falta de memoria.",
        ("checkpoint_pool", false) => "MiB of RAM for conversation checkpoints, which avoid reading again a text already read.\n\
            On Windows this memory counts towards the commit limit: 1024 helps if Basalt fails for lack of memory.",
        ("kv_resident", true) => "Tokens de la conversación que se quedan en la VRAM; el resto va a la RAM. Lo normal es todo en la VRAM (a la derecha del todo). Mínimo: 20K.\n\
            Permite contextos muy largos en GPUs pequeñas, algo más lento. No funciona con k8v4.",
        ("kv_resident", false) => "Conversation tokens that stay in VRAM; the rest go to RAM. Usually all of them stay in VRAM (the right end). Minimum: 20K.\n\
            Allows very long contexts on small GPUs, a bit slower. Does not work with k8v4.",
        ("profile_save", true) => "Fichero donde Basalt guarda qué expertos usas más, para colocarlos en la GPU desde el principio la próxima vez.\n\
            Se guarda al detenerlo y cada 10 minutos. Vacío: no se guarda y se usa el perfil de serie.",
        ("profile_save", false) => "File where Basalt saves which experts you use most, to place them on the GPU from the start next time.\n\
            Saved when stopping and every 10 minutes. Empty: not saved, and the built-in profile is used.",
        ("max_running", true) => "Peticiones que se atienden a la vez (1 a 64); las demás esperan su turno.\n\
            Más de 1 ayuda con varios clientes o agentes en paralelo, pero reserva más memoria al arrancar.",
        ("max_running", false) => "Requests served at the same time (1 to 64); the rest wait their turn.\n\
            More than 1 helps with several clients or parallel agents, but sets aside more memory at the start.",
        ("conv_ram", true) => "MiB de RAM para guardar conversaciones que no están en uso y retomarlas sin volver a leerlas. 0: desactivado.\n\
            Útil si alternas entre varios chats largos y te sobra RAM.",
        ("conv_ram", false) => "MiB of RAM to keep conversations that are not in use and resume them without reading them again. 0: off.\n\
            Useful if you switch between several long chats and have RAM to spare.",
        ("conv_disk", true) => "MiB de disco para guardar conversaciones de 8192 tokens o más, también después de reiniciar Basalt. 0: desactivado.\n\
            Las conversaciones quedan escritas en la carpeta de caché de Basalt.",
        ("conv_disk", false) => "MiB of disk to keep conversations of 8192 tokens or more, also after restarting Basalt. 0: off.\n\
            The conversations are written to Basalt's cache folder.",
        ("alias", true) => "Nombre del modelo que ven los clientes en la API. Vacío: el que trae el fichero.",
        ("alias", false) => "Model name clients see in the API. Empty: the one stored in the file.",
        ("listen", true) => "Quién puede conectarse a Basalt.\n\
            \n\
            • Solo este equipo: lo normal y lo más seguro.\n\
            • Red local: también otros dispositivos de tu red. Pon antes una clave de API: sin ella, cualquiera de la red puede usarlo.\n\
            \n\
            En los otros dispositivos se usa la dirección que sale a la izquierda, no 127.0.0.1. La primera vez, Windows puede pedir permiso para Python: es el servidor de Basalt.",
        ("listen", false) => "Who can connect to Basalt.\n\
            \n\
            • This PC only: the usual and safest choice.\n\
            • Local network: other devices on your network too. Set an API key first: without one, anyone on the network can use it.\n\
            \n\
            Other devices use the address shown on the left, not 127.0.0.1. The first time, Windows may ask for permission for Python: it is the server of Basalt.",
        ("api_key_file", true) => "Fichero de texto cuya primera línea es la clave que deben enviar los clientes. Vacío: sin clave.\n\
            Esta app la lee de ahí para hablar con Basalt; no la guarda en su configuración.",
        ("api_key_file", false) => "Text file whose first line is the key clients must send. Empty: no key.\n\
            This app reads it from there to talk to Basalt; it does not store it in its settings.",
        ("idle_unload", true) => "Saca el modelo de la memoria cuando pasa ese tiempo sin peticiones y libera la VRAM y la RAM. El servidor sigue en marcha.\n\
            La siguiente petición lo vuelve a cargar, lo que puede tardar medio minuto o más. Útil si dejas Basalt abierto y usas el equipo para otras cosas.",
        ("idle_unload", false) => "Unloads the model after that long without requests, releasing the VRAM and the RAM. The server stays up.\n\
            The next request loads it again, which can take half a minute or more. Useful if you leave Basalt open and use the computer for other things.",
        ("close_action", true) if !crate::platform::has_tray() => "Qué hace la X de la ventana mientras Basalt está en marcha. Con Basalt detenido, siempre cierra la app.\n\
            \n\
            • Detenerlo y salir: libera el modelo, guarda el perfil de expertos, detiene Basalt y cierra la app.\n\
            • Salir sin detenerlo: cierra la app y deja Basalt sirviendo, para liberar la memoria de la app. Para detenerlo, vuelve a abrirla.",
        ("close_action", true) => "Qué hace la X de la ventana mientras Basalt está en marcha. Con Basalt detenido, siempre cierra la app.\n\
            \n\
            • A la bandeja: la app sigue junto al reloj; clic en su icono para volver. Basalt sigue en marcha.\n\
            • Detenerlo y salir: libera el modelo, guarda el perfil de expertos, detiene Basalt y cierra la app.\n\
            • Salir sin detenerlo: cierra la app y deja Basalt sirviendo, para liberar la memoria de la app. Para detenerlo, vuelve a abrirla.",
        ("close_action", false) if !crate::platform::has_tray() => "What the window's X does while Basalt runs. With Basalt stopped, it always closes the app.\n\
            \n\
            • Stop it and quit: unloads the model, saves the expert profile, stops Basalt and quits the app.\n\
            • Quit, leave it on: quits the app and leaves Basalt serving, to free the app's memory. To stop it, open the app again.",
        ("close_action", false) => "What the window's X does while Basalt runs. With Basalt stopped, it always closes the app.\n\
            \n\
            • To the tray: the app stays by the clock; click its icon to come back. Basalt keeps running.\n\
            • Stop it and quit: unloads the model, saves the expert profile, stops Basalt and quits the app.\n\
            • Quit, leave it on: quits the app and leaves Basalt serving, to free the app's memory. To stop it, open the app again.",
        ("gpu", true) => "Tarjetas que se usan, con los números de nvidia-smi: 0, 0,1 o all. La primera es la principal. Con dos o más hay que elegir también el modo.",
        ("gpu", false) => "Cards to use, as nvidia-smi numbers them: 0, 0,1 or all. The first is the main one. With two or more you must also choose the mode.",
        ("gpu_mode", true) => "Qué hacen juntas dos o más tarjetas.\n\
            \n\
            • peer: la principal ejecuta todas las capas y las demás ayudan con los expertos.\n\
            • split: las capas se reparten entre ellas.\n\
            • tensor: cada capa se reparte; no todos los modelos lo admiten.\n\
            • pool: una copia del modelo en cada tarjeta.",
        ("gpu_mode", false) => "What two or more cards do together.\n\
            \n\
            • peer: the main card runs every layer and the others help with the experts.\n\
            • split: the layers are divided among them.\n\
            • tensor: each layer is divided; not every model supports it.\n\
            • pool: one copy of the model on each card.",
        _ => "",
    }
}

/// Standard (Spanish, English) label of a known launch option. Used to translate labels stored in the JSON.
pub fn standard_label(key: &str) -> Option<(&'static str, &'static str)> {
    Some(match key {
        "context" => ("Contexto", "Context"),
        "kv" => ("Caché KV", "KV cache"),
        "drafter" => ("Drafter", "Drafter"),
        "port" => ("Puerto", "Port"),
        "vision" => ("Visión", "Vision"),
        "ple_io" => ("Tabla n-gram", "N-gram table"),
        "vram_reserve" => ("Reserva VRAM", "VRAM reserve"),
        "ram_reserve" => ("Reserva RAM", "RAM reserve"),
        "resident_budget" => ("Expertos RAM", "Experts RAM"),
        "checkpoint_pool" => ("Checkpoints", "Checkpoints"),
        "kv_resident" => ("KV en VRAM", "KV in VRAM"),
        "profile_save" => ("Perfil", "Profile"),
        "max_running" => ("Simultáneas", "Concurrent"),
        "conv_ram" => ("Chats en RAM", "Chats in RAM"),
        "conv_disk" => ("Chats en disco", "Chats on disk"),
        "alias" => ("Alias", "Alias"),
        "listen" => ("Acceso", "Access"),
        "api_key_file" => ("Clave API", "API key"),
        "idle_unload" => ("Liberar modelo", "Auto-unload"),
        "close_action" => ("Al cerrar con Basalt en marcha", "On close, with Basalt running"),
        "gpu" => ("GPU", "GPU"),
        "gpu_mode" => ("Modo GPU", "GPU mode"),
        _ => return None,
    })
}

/// Standard (Spanish, English) label of a choice value that has words in it.
pub fn standard_choice_label(key: &str, value: &str) -> Option<(&'static str, &'static str)> {
    match value {
        "tray" => Some(("A la bandeja", "To the tray")),
        "stop" => Some(("Detenerlo y salir", "Stop it and quit")),
        "leave" => Some(("Salir sin detenerlo", "Quit, leave it on")),
        "" if key == "idle_unload" => Some(("Nunca", "Never")),
        "300" => Some(("5 minutos", "5 minutes")),
        "900" => Some(("15 minutos", "15 minutes")),
        "1800" => Some(("30 minutos", "30 minutes")),
        "3600" => Some(("1 hora", "1 hour")),
        "off" => Some(("Sin drafter", "No drafter")),
        "" => Some(("Por defecto", "Default")),
        "127.0.0.1" => Some(("Solo este equipo", "This PC only")),
        "0.0.0.0" => Some(("Red local", "Local network")),
        _ => None,
    }
}

/// Standard (Spanish, English) label of a status field, by its path.
pub fn standard_field_label(path: &str) -> Option<(&'static str, &'static str)> {
    Some(match path {
        "model" => ("Modelo", "Model"),
        "context.max_positions" => ("Contexto", "Context"),
        "uptime_s" => ("Activo", "Uptime"),
        "activity.requests" => ("Peticiones", "Requests"),
        "machine.gpu.power_w" => ("Potencia", "Power"),
        _ => return None,
    })
}

/// Why something failed, when it is told in English by the app itself or by what it uses: the usual reasons, in words anybody
/// would use. Anything else stays as it is (those of Windows already come in its language).
pub fn reason(lang: Lang, text: &str) -> String {
    if text == "multiple hard links" {
        return t(lang, "file_locked_linked").into();
    }
    const REASONS: &[(&str, &str, &str)] = &[
        ("unverified runtime folder", "Magma no puede verificar que la carpeta del entorno sea suya", "Magma cannot verify that it owns the runtime folder"),
        ("invalid download file", "el archivo de descarga no es válido", "invalid download file"),
        ("download destination busy", "otra operación está usando este destino", "another operation is using this destination"),
        ("SHA-256 mismatch", "el archivo descargado no es el publicado", "the downloaded file is not the published one"),
        ("closed early", "se ha cortado la conexión", "the connection was cut"),
        ("Dns Failed", "no hay conexión a Internet", "there is no Internet connection"),
        ("Connection Failed", "no se ha podido conectar", "it could not connect"),
        ("timed out", "ha tardado demasiado en responder", "it took too long to answer"),
        ("timeout", "ha tardado demasiado", "it took too long"),
        ("HTTP 429", "demasiadas consultas seguidas: prueba dentro de un rato", "too many requests: try again in a while"),
        ("HTTP 5", "el servidor no responde bien: prueba más tarde", "the server is having trouble: try again later"),
        ("the release has no version", "la versión publicada no tiene número", "the published version has no number"),
        ("the new version does not start", "la versión nueva no arranca", "the new version does not start"),
        ("nothing to install", "no hay nada que instalar", "there is nothing to install"),
        ("unexpected address", "la descarga no viene del sitio esperado", "the download does not come from the expected place"),
        ("no uv.lock or requirements.txt", "esa versión no dice qué paquetes necesita", "that version does not say which packages it needs"),
        ("the CUDA packages do not have", "a los paquetes de CUDA les faltan archivos", "the CUDA packages lack some files"),
        ("response without tokens", "no ha llegado ninguna respuesta", "no reply arrived"),
    ];
    match REASONS.iter().find(|r| text.contains(r.0)) {
        Some(r) if lang == Lang::Es => r.1.into(),
        Some(r) => r.2.into(),
        None => text.into(),
    }
}

pub fn t(lang: Lang, key: &str) -> &'static str {
    let es = lang == Lang::Es;
    macro_rules! s {
        ($e:expr, $n:expr) => {
            if es {
                $e
            } else {
                $n
            }
        };
    }
    match key {
        // status
        "stopped" => s!("Detenido", "Stopped"),
        "starting" => s!("Cargando", "Loading"),
        "beginning" => s!("Iniciando", "Starting"),
        "restarting" => s!("Reiniciando", "Restarting"),
        "running" => s!("En marcha", "Running"),
        "idle" => s!("Servidor en línea, sin modelo cargado", "Server online, no model loaded"),
        // steps of the load and of the stop, for the button (launcher.rs): 40 characters at most
        "load_settings" => s!("Leyendo los ajustes", "Reading the settings"),
        "load_avx2" => s!("Usando AVX-2 en la CPU", "Using AVX-2 on the CPU"),
        "load_plan" => s!("Planificando el reparto de pesos", "Planning weight allocation"),
        "load_experts" => s!("Repartiendo los expertos", "Distributing the experts"),
        "load_ram_free" => s!("Comprobando la RAM libre", "Checking free RAM"),
        "load_ssd" => s!("Algunos expertos se quedan en el SSD", "Some experts stay on the SSD"),
        "load_gpu" => s!("Cargando pesos en la GPU", "Loading weights into the GPU"),
        "load_ram" => s!("Cargando pesos en la RAM", "Loading weights into RAM"),
        "load_weights" => s!("Cargando los pesos del modelo", "Loading model weights"),
        "load_done" => s!("Pesos cargados", "Weights loaded"),
        "load_kv" => s!("Preparando la caché KV", "Preparing the KV cache"),
        "load_slots" => s!("Preparando las conversaciones", "Preparing the conversations"),
        "load_network" => s!("Abriendo a la red local", "Opening to the local network"),
        "load_restart" => s!("El motor ha fallado: reiniciándolo", "The engine failed: restarting it"),
        "load_failed" => s!("No se ha podido cargar", "It could not be loaded"),
        "load_other" => s!("Preparando Basalt", "Preparing Basalt"),
        "load_video_on" => s!("Vídeo activado", "Video on"),
        "load_video" => s!("Vídeo desactivado", "Video off"),
        "unload_busy" => s!("Esperando a que acabe la respuesta", "Waiting for the reply to finish"),
        "unload_ram" => s!("Liberando la RAM", "Freeing RAM"),
        "unload_vram" => s!("Liberando la VRAM", "Freeing VRAM"),
        "unload_close" => s!("Cerrando Basalt", "Closing Basalt"),
        "almost" => s!("Últimos preparativos…", "Almost ready…"),
        "pick_model" => s!("Elige un modelo", "Choose a model"),
        "model_short" => s!("Modelo", "Model"),
        "stopping" => s!("Deteniendo…", "Stopping…"),
        "error" => s!("Error", "Error"),
        // buttons
        "start" => s!("Iniciar Basalt", "Start Basalt"),
        "stop" => s!("Detener Basalt", "Stop Basalt"),
        "stopping_btn" => s!("Deteniendo…", "Stopping…"),
        "open_web" => s!("Abrir navegador", "Open browser"),
        // chat
        "chat" => s!("Chat", "Chat"),
        "chat_hello" => s!("¿En qué te ayudo?", "How can I help?"),
        "chat_write" => s!("Escribe un mensaje", "Write a message"),
        "chat_new" => s!("Nuevo chat", "New chat"),
        "chat_attach" => s!("Adjuntar", "Attach"),
        "chat_file" => s!("Archivo…", "File…"),
        "chat_folder" => s!("Carpeta…", "Folder…"),
        "folder_close" => s!("Quitar la carpeta del chat", "Remove the folder from the chat"),
        "folder_read" => s!("Solo leer", "Read only"),
        "folder_read_hint" => s!("El modelo puede ver los archivos, pero no cambiarlos", "The model can see the files, but not change them"),
        "folder_write" => s!("Leer y escribir", "Read and write"),
        "folder_write_hint" => s!("El modelo puede crear y cambiar archivos dentro de esta carpeta sin preguntar. Nunca borra ni ejecuta nada. Antes de editar un archivo se guarda una copia del original.", "The model can create and change files in this folder without asking. It never deletes or runs anything. A copy of the original is saved before editing a file."),
        "folder_mention" => s!("Añadirlo al mensaje", "Add it to the message"),
        "folder_open_file" => s!("Clic para abrirlo", "Click to open it"),
        "folder_file_missing" => s!("No se puede abrir {file}: ya no está ahí, o el sistema no deja leerlo.", "{file} cannot be opened: it is no longer there, or the system does not let it be read."),
        "folder_file_large" => s!("{file} es demasiado grande para verlo aquí.", "{file} is too large to see it here."),
        "folder_file_not_text" => s!("{file} no es un archivo de texto.", "{file} is not a text file."),
        "file_edit" => s!("Editar", "Edit"),
        "file_edit_hint" => s!("Abrir el archivo como está ahora, para cambiarlo a mano", "Open the file as it is now, to change it by hand"),
        "file_close" => s!("Cerrar el archivo", "Close the file"),
        "file_save_hint" => s!("Si lo guardas, los cambios que hizo el modelo en este archivo ya no se podrán deshacer.", "If you save it, the changes the model made to this file can no longer be undone."),
        "file_unsaved" => s!("Hay cambios sin guardar.", "There are unsaved changes."),
        "file_do_not_save" => s!("No guardar", "Don't save"),
        "file_changed" => s!("El archivo ha cambiado mientras lo editabas.", "The file has changed while you were editing it."),
        "file_gone" => s!("El archivo ya no está en la carpeta.", "The file is no longer in the folder."),
        "file_keep_mine" => s!("Guardar lo mío", "Save mine"),
        "file_load_new" => s!("Cargar el nuevo", "Load the new one"),
        "file_save_again" => s!("Guardarlo de nuevo", "Save it again"),
        "file_retry" => s!("Probar otra vez", "Try again"),
        "file_not_saved" => s!("No se pudo guardar el archivo. Tus cambios siguen en el editor.", "Couldn’t save the file. Your changes are still in the editor."),
        "file_save_access" => s!("Guardar cambiaría el propietario o los permisos. Magma dejó el archivo intacto. Tus cambios siguen en el editor.", "Saving would change ownership or permissions. Magma left the file untouched. Your changes are still in the editor."),
        "file_save_denied" => s!("Se denegó el acceso para escribir en el archivo. Tus cambios siguen en el editor.", "Write access to the file was denied. Your changes are still in the editor."),
        "file_save_attributes" => s!("Magma no puede conservar algunos atributos del archivo. Dejó el archivo intacto. Tus cambios siguen en el editor.", "Magma can’t preserve some file attributes. It left the file untouched. Your changes are still in the editor."),
        "file_save_metadata" => s!("Magma no puede conservar todos los datos asociados al archivo. Dejó el archivo intacto. Tus cambios siguen en el editor.", "Magma can’t preserve all the file’s additional data. It left the file untouched. Your changes are still in the editor."),
        "file_save_indexing" => s!("No se pudo confirmar la configuración de indexación. Tus cambios siguen en el editor.", "Magma couldn’t verify the indexing setting. Your changes are still in the editor."),
        "file_uncertain" => s!("No se pudo confirmar el guardado. Tus cambios siguen en el editor. Revisa el archivo antes de volver a intentarlo.", "Magma couldn’t confirm the save. Your changes are still in the editor. Check the file before trying again."),
        "file_reviewed" => s!("Ya lo he revisado", "I’ve checked the file"),
        "file_save_copy" => s!("Guardar una copia", "Save a copy"),
        "file_copy_word" => s!("copia", "copy"),
        "file_copy_where" => s!("Guardar una copia junto al original, con este nombre:", "Save a copy beside the original, with this name:"),
        "file_copy_where_in" => s!("Guardar una copia en {dir}, junto al original, con este nombre:", "Save a copy in {dir}, beside the original, with this name:"),
        "file_copy_help" => s!("Solo tú podrás abrir la copia. Se queda en la carpeta del proyecto, así que el modelo, git y otros programas que trabajen en ella podrán verla. Conserva la marca de procedencia del original y su exclusión de la indexación. El original no cambia.", "Only you will be able to open the copy. It stays in the project folder, so the model, git and other programs working there can see it. It keeps the original’s origin information and indexing exclusion. The original doesn’t change."),
        "file_copy_confirm" => s!("Guardar la copia", "Save the copy"),
        "file_copy_collision" => s!("Ya existe un archivo con ese nombre. Elige otro.", "A file with that name already exists. Choose another name."),
        "file_copy_name" => s!("Tiene que ser un solo nombre, con la misma extensión que el original.", "Use a single name with the same extension as the original."),
        "file_copy_metadata" => s!("No se puede hacer una copia: el archivo tiene datos asociados que Magma no sabe conservar. Tus cambios siguen en el editor.", "A copy can’t be made: the file has attached data that Magma can’t preserve. Your changes are still in the editor."),
        "file_copy_unsafe" => s!("No se puede crear una copia segura en esta carpeta. Tus cambios siguen en el editor.", "A safe copy can’t be created in this folder. Your changes are still in the editor."),
        "file_copy_failed" => s!("No se pudo guardar la copia. Tus cambios siguen en el editor.", "Couldn’t save the copy. Your changes are still in the editor."),
        "file_copy_uncertain" => s!("No se pudo confirmar la copia. Revisa «{path}» antes de volver a intentarlo. Tus cambios siguen en el editor.", "Magma couldn’t confirm the copy. Check “{path}” before trying again. Your changes are still in the editor."),
        "file_copy_done" => s!("Se guardó la copia en «{path}». El original no cambió y tus cambios siguen aquí sin guardar.", "Copy saved to “{path}”. The original didn’t change, and your changes are still here, unsaved."),
        "file_copy_open" => s!("Abrir la copia", "Open the copy"),
        "file_copy_stay" => s!("Seguir aquí", "Stay here"),
        "file_copy_differs" => s!("La copia ya no tiene lo que escribiste, así que sigues aquí. Tus cambios siguen en el editor.", "The copy no longer has what you wrote, so you stay here. Your changes are still in the editor."),
        "file_read_only" => s!("Solo lectura", "Read only"),
        "file_locked_shape" => s!("Guardarlo desde aquí cambiaría su codificación o sus saltos de línea.", "Saving it from here would change its encoding or its line breaks."),
        "file_locked_size" => s!("Es demasiado grande para editarlo aquí.", "It is too large to edit it here."),
        "file_locked_own" => s!("Es de git o de Magma: cambiarlo a mano podría estropearlo.", "It belongs to git or to Magma: changing it by hand could break it."),
        "file_locked_linked" => s!("Este archivo puede tener otros nombres. Editarlo afectaría a todos ellos.", "This file may have other names. Editing it would affect all of them."),
        "folder_new_letter" => s!("N", "N"),
        "folder_changed_letter" => s!("C", "C"),
        "folder_count_read" => s!("{n} leídos", "{n} read"),
        "folder_count_read_1" => s!("1 leído", "1 read"),
        "folder_count_changed" => s!("{n} cambiados", "{n} changed"),
        "folder_count_changed_1" => s!("1 cambiado", "1 changed"),
        "folder_count_new" => s!("{n} nuevos", "{n} new"),
        "folder_count_new_1" => s!("1 nuevo", "1 new"),
        "folder_undo_all" => s!("Deshacer todo", "Undo all"),
        "folder_undo_edits" => s!("Deshacer ediciones", "Undo edits"),
        "folder_keep_new" => s!("Se conserva", "Kept"),
        "folder_retain_hint" => s!(
            "Los archivos nuevos se mueven a la carpeta de recuperación. Puedes abrirla desde el historial incluso después de borrar el chat.",
            "New files move to the recovery folder. You can open it from history even after deleting the chat."
        ),
        "folder_keep_new_hint" => s!(
            "En este chat puedes deshacer las ediciones. Los archivos nuevos se conservan en el proyecto.",
            "In this chat you can undo edits. New files stay in the project."
        ),
        "folder_undo" => s!("Deshacer", "Undo"),
        "folder_undone" => s!("Deshecho", "Undone"),
        "folder_not_undone" => s!("No se ha podido deshacer el cambio en {file}.", "Could not undo the change to {file}."),
        "folder_rollback" => s!("No se pudo verificar {file}. Se ha devuelto a su ubicación original.", "Could not verify {file}. It was moved back to its original location."),
        "folder_review" => s!("Deshacer se ha interrumpido. Revisa el archivo en {place}.", "Undo was interrupted. Check the file at {place}."),
        "folder_check" => s!("Revisar", "Review"),
        "folder_reading" => s!("Leyendo {file} …", "Reading {file} …"),
        "folder_writing" => s!("Escribiendo {file} …", "Writing {file} …"),
        "folder_looking" => s!("Mirando la carpeta…", "Looking through the folder…"),
        "folder_looked" => s!("Ha mirado la carpeta", "Looked through the folder"),
        "folder_read_one" => s!("Ha leído {file}", "Read {file}"),
        "folder_read_many" => s!("Ha leído {n} archivos", "Read {n} files"),
        "folder_created" => s!("Ha creado {file}", "Created {file}"),
        "folder_changed" => s!("Ha cambiado {file}", "Changed {file}"),
        "folder_searched" => s!("Búsqueda:", "Searched for"),
        "folder_listed" => s!("Contenido de", "Contents of"),
        "folder_failed" => s!("no se pudo", "failed"),
        "folder_missing" => s!("No se encuentra la carpeta {file}.", "Folder {file} was not found."),
        "folder_too_wide" => s!("{file} es demasiado grande para el modelo. Elige la carpeta de un proyecto.", "{file} is too big for the model. Choose a project folder."),
        "folder_recovery_private" => s!(
            "Elige otra carpeta. El modelo no puede acceder a la carpeta de recuperación de Magma ni a las carpetas que la contienen.",
            "Choose a different folder. The model cannot access Magma’s recovery folder or folders that contain it."
        ),
        "folder_repeated" => s!("{file} ya está en el entorno, o dentro de otra de sus carpetas.", "{file} is already in the workspace, or inside another of its folders."),
        "space" => s!("Entorno", "Workspace"),
        "spaces" => s!("Entornos", "Workspaces"),
        "space_hint" => s!("Una o varias carpetas en las que el modelo puede trabajar", "One or more folders the model can work in"),
        "space_none" => s!("Aún no hay entornos. Añade una carpeta.", "No workspaces yet. Add a folder."),
        "space_add" => s!("Añadir", "Add"),
        "space_add_hint" => s!("Elige una carpeta para crear un entorno", "Choose a folder to create a workspace"),
        "space_leave" => s!("Salir", "Leave"),
        "space_leave_hint" => s!("Seguir el chat sin carpetas", "Go on with the chat without folders"),
        "space_change" => s!("Editar", "Edit"),
        "space_edit" => s!("Editar entorno", "Edit workspace"),
        "space_name" => s!("Nombre", "Name"),
        "space_folders" => s!("Carpetas", "Folders"),
        "space_folder_out" => s!("Quitar del entorno; la carpeta no se borra", "Remove from the workspace; the folder is not deleted"),
        "space_add_folder" => s!("Añadir carpeta…", "Add a folder…"),
        "space_remove" => s!("¿Quitar?", "Remove?"),
        "space_remove_hint" => s!("Quitar de la lista; las carpetas no se borran", "Remove from the list; the folders are not deleted"),
        "space_not_saved" => s!("No se pudieron guardar los entornos: {error}", "Could not save the workspaces: {error}"),
        "git_missing" => s!("Git no está instalado en este equipo.", "Git is not installed on this computer."),
        "git_start" => s!("Iniciar git aquí", "Start git here"),
        "git_start_hint" => s!("Esta carpeta no tiene git. Pulsa para iniciarlo.", "This folder has no git. Click to start it."),
        "git_clean" => s!("Sin cambios pendientes", "Nothing to commit"),
        "git_dirty" => s!("Archivos con cambios sin commit: {n}", "Files with uncommitted changes: {n}"),
        "git_nothing" => s!("Sin cambios pendientes", "Nothing to commit"),
        "git_commit_menu" => s!("Hacer commit…", "Commit…"),
        "git_copy" => s!("Copiar nombre de la rama", "Copy the branch name"),
        "git_switch" => s!("Cambiar de rama", "Switch branch"),
        "set_git_switch_from_subfolder" => s!("Permitir cambiar de rama desde subcarpetas con confirmación", "Allow switching branches from subfolders with confirmation"),
        "git_switch_blocked" => s!("Para cambiar de rama, abre la raíz del repositorio o activa el cambio desde subcarpetas en Ajustes → Chat.", "To switch branches, open the repository root or enable switching from subfolders in Settings → Chat."),
        "git_switch_confirm" => s!("Cambiar a «{branch}» afecta a todo el repositorio, incluidos los archivos fuera de la carpeta abierta.\n\n{root}", "Switching to “{branch}” affects the entire repository, including files outside the open folder.\n\n{root}"),
        "git_commit" => s!("Commit", "Commit"),
        "git_commit_in" => s!("Commit en {branch}", "Commit to {branch}"),
        "git_changes" => s!("{n} archivos", "{n} files"),
        "git_changes_1" => s!("1 archivo", "1 file"),
        "git_gone_letter" => s!("B", "D"),
        "git_message" => s!("Qué has cambiado", "What you changed"),
        "git_committed" => s!("Commit hecho", "Committed"),
        "git_who" => s!("Git no sabe quién eres. Configura tu nombre y tu correo con git config --global user.name y user.email.", "Git does not know who you are. Set your name and email with git config --global user.name and user.email."),
        "git_would_lose" => s!("Al cambiar de rama se perderían cambios. Haz antes un commit.", "Switching branches would lose changes. Commit them first."),
        "folder_no_tools" => s!("Este modelo no puede trabajar con carpetas.", "This model cannot work with folders."),
        "diff_open" => s!("Ver los cambios al lado", "See the changes beside the chat"),
        "diff_close" => s!("Cerrar los cambios", "Close the changes"),
        "diff_next" => s!("Cambio siguiente", "Next change"),
        "diff_before" => s!("Cambio anterior", "Previous change"),
        "diff_same" => s!("{n} líneas sin cambios", "{n} unchanged lines"),
        "diff_same_1" => s!("1 línea sin cambios", "1 unchanged line"),
        "diff_more" => s!("Ver al lado las {n} líneas que faltan", "See the other {n} lines beside the chat"),
        "diff_whole" => s!("Clic para ver el archivo entero", "Click to see the whole file"),
        "folder_edited_note" => "(Note: I have edited by hand: {files}. Read them again before using or changing them.)",
        "folder_undone_note" => "(Note: I have undone your changes to: {files}. Read them again before changing them.)",
        "chat_camera" => s!("Foto con la cámara", "Photo with the camera"),
        "chat_history" => s!("Historial", "History"),
        "chat_history_off" => s!("El historial está desactivado en los ajustes", "History is turned off in the settings"),
        "chat_no_history" => s!("Todavía no hay chats guardados", "No saved chats yet"),
        "recovery_open" => s!("Abrir carpeta de recuperación", "Open recovery folder"),
        "recovery_review" => s!("Revisar carpeta de recuperación", "Review recovery folder"),
        "recovery_hint" => s!(
            "Puedes recuperar los archivos guardados aquí aunque hayas borrado el chat.",
            "You can recover files saved here even after deleting the chat."
        ),
        "recovery_unavailable" => s!("No se ha podido abrir la carpeta de recuperación.", "Could not open the recovery folder."),
        "chat_delete" => s!("¿Borrar?", "Delete?"),
        "yes" => s!("Sí", "Yes"),
        "no" => s!("No", "No"),
        "yesterday" => s!("ayer", "yesterday"),
        "months" => s!("ene feb mar abr may jun jul ago sep oct nov dic", "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec"),
        "chat_not_saved" => s!("No se pudo guardar el chat: {error}", "Could not save the chat: {error}"),
        "chat_not_opened" => s!("No se pudo abrir ese chat.", "Could not open that chat."),
        "chat_incognito" => s!("Incógnito: el chat no se guarda", "Incognito: the chat is not saved"),
        "chat_incognito_leave" => s!("Salir del modo incógnito: este chat se perderá", "Leave incognito mode: this chat will be lost"),
        "chat_incognito_title" => s!("Chat incógnito", "Incognito chat"),
        "chat_incognito_hint" => s!("No se guardará en el historial", "It will not be saved to the history"),
        "chat_incognito_disk" => s!("Basalt sí guardaría una conversación larga: «Chats en disco» está activado en los ajustes.", "Basalt would still store a long conversation: \"Chats on disk\" is turned on in the settings."),
        "chat_left" => s!("Queda un {n} % de contexto", "{n} % of the context left"),
        "chat_left_short" => s!("Queda un {n} %", "{n} % left"),
        "chat_full" => s!("El contexto está lleno", "The context is full"),
        "chat_carry_on" => s!("Continuar en otro", "Continue in a new chat"),
        "chat_carry_on_hint" => s!("El modelo resume esta conversación en un mensaje para empezar otro chat. Podrás repasarlo antes de enviarlo. Este chat se queda en el historial.", "The model summarizes this conversation in a message to start another chat. You can check it before sending it. This chat stays in the history."),
        "chat_summing_up" => s!("Resumiendo la conversación… {n}", "Summarizing the conversation… {n}"),
        "chat_summed_up" => s!("Repasa el resumen y envíalo para continuar", "Check the summary and send it to continue"),
        "chat_no_summary" => s!("No se pudo resumir la conversación.", "Could not summarize the conversation."),
        // (only the model reads it. In Spanish, Gemma 4 summed up in Spanish whatever the language of the conversation was)
        "chat_summary_prompt" => "This conversation will continue in a new chat, which will not see any of this one. Write the first message of that chat as if I were writing it: what I want to achieve, what has already been decided or found out, the essential data, names and pieces of code, where we are and what the next step is. Be complete but concise. Answer only with that message, without introducing it or commenting on it. Important: write it in the language I have been writing to you in throughout the conversation, even if it is not the language of these instructions.",
        "sec_colors" => s!("Colores", "Colors"),
        "theme_dark" => s!("Oscuro", "Dark"),
        "theme_light" => s!("Claro", "Light"),
        "theme_auto" => s!("Según el sistema", "Same as the system"),
        "set_color_blind" => s!("Colores para daltónicos", "Color-blind friendly colors"),
        "sec_chat_context" => s!("Contexto usado", "Context used"),
        "set_chat_tokens" => s!("En tokens", "In tokens"),
        "set_chat_percent" => s!("En porcentaje", "As a percentage"),
        "sec_chat_start" => s!("Al terminar de cargar Basalt", "When Basalt finishes loading"),
        "set_chat_start" => s!("Abrir el chat", "Open the chat"),
        "sec_chat_size" => s!("Tamaño del texto", "Text size"),
        "set_size_normal" => s!("Normal", "Normal"),
        "set_size_large" => s!("Grande", "Large"),
        "set_size_larger" => s!("Muy grande", "Extra large"),
        "sec_git_branch" => s!("Rama de los repositorios nuevos", "Branch of new repositories"),
        "set_git_branch_note" => s!("Nombre de la primera rama al iniciar git desde el chat. Los repositorios que ya existen no cambian, y la configuración de git de tu equipo tampoco.", "Name of the first branch when you start git from the chat. Existing repositories do not change, and neither do the git settings of your computer."),
        "sec_chat_instructions" => s!("Instrucciones para el modelo", "Instructions for the model"),
        "set_instructions_hint" => s!("Por ejemplo: responde en español y ve al grano.", "For example: answer in English and get to the point."),
        "set_instructions_note" => s!("Se envían al principio de cada conversación del chat de Magma, también en las de incógnito. Ocupan contexto: mejor unas pocas líneas.\nLos demás programas que usan Basalt no las reciben.", "They are sent at the start of every conversation in Magma's chat, incognito ones included. They use up context, so a few lines are best.\nOther programs that use Basalt do not receive them."),
        "set_chat_history" => s!("Guardar los chats en el historial", "Save chats to the history"),
        "chat_again" => s!("Repetir", "Try again"),
        "chat_edit" => s!("Editar pregunta", "Edit question"),
        "chat_editing" => s!("Editando la última pregunta", "Editing the last question"),
        "chat_paste" => s!("Pegar imagen", "Paste image"),
        "chat_paste_files" => s!("Pegar archivos", "Paste files"),
        "chat_photo" => s!("Haz la foto y se adjuntará sola", "Take the photo and it will be attached"),
        "chat_no_camera" => s!("No se pudo abrir la app Cámara de Windows.", "Could not open the Windows Camera app."),
        "chat_drop" => s!("Suelta para adjuntar", "Drop to attach"),
        "chat_drop_folder" => s!("Suelta para trabajar en esta carpeta", "Drop to work in this folder"),
        "chat_drop_hint" => s!("Puedes soltar aquí archivos, imágenes o una carpeta", "You can drop files, images or a folder here"),
        "chat_export" => s!("Exportar el chat", "Export the chat"),
        "chat_exported" => s!("Chat exportado", "Chat exported"),
        "chat_not_exported" => s!("No se pudo exportar el chat: {error}", "Could not export the chat: {error}"),
        "chat_import" => s!("Importar", "Import"),
        "chat_import_hint" => s!("Importar chats exportados", "Import exported chats"),
        "chat_import_title" => s!("Este chat casi llena el contexto", "This chat almost fills the context"),
        "chat_import_tight" => s!("{file} ocupa {used} tokens, el {part} del contexto ({total}). Quedará poco sitio para continuar.", "{file} takes {used} tokens, {part} of the context ({total}). There will be little room to go on."),
        "chat_import_over" => s!("{file} no se ha importado: ocupa {used} tokens y el contexto es de {total}.", "{file} was not imported: it takes {used} tokens and the context is {total}."),
        "chat_keep_title" => s!("¿Qué hacer con este chat?", "What about this chat?"),
        "chat_keep_text" => s!("Ocupa unos {used} tokens: el {part} del nuevo contexto ({total}).", "It takes about {used} tokens: {part} of the new context ({total})."),
        "chat_keep_tight" => s!("Ocupa unos {used} tokens: el {part} del nuevo contexto ({total}). Quedará poco sitio para continuar.", "It takes about {used} tokens: {part} of the new context ({total}). There will be little room to go on."),
        "chat_keep_over" => s!("Ocupa unos {used} tokens y no cabe en el nuevo contexto ({total}).", "It takes about {used} tokens and does not fit in the new context ({total})."),
        "chat_keep" => s!("Mantener el chat", "Keep the chat"),
        "chat_keep_new" => s!("Empezar uno nuevo", "Start a new one"),
        "chat_import_files" => s!("Chats de Magma", "Magma chats"),
        "chat_imported" => s!("Chat importado", "Chat imported"),
        "chat_not_imported" => s!("{file}: no es un chat exportado por Magma.", "{file}: not a chat exported by Magma."),
        "chat_context_of" => s!("Contexto: {tokens} tokens", "Context: {tokens} tokens"),
        "chat_context_over" => s!("No cabe en el contexto actual ({total})", "It does not fit in the current context ({total})"),
        "export_page" => s!("Página web", "Web page"),
        "export_you" => s!("Tú", "You"),
        "export_files" => s!("Archivos", "Files"),
        "export_changed" => s!("Archivos cambiados", "Files changed"),
        "chat_missing" => s!("No se encuentra {file}: se ha movido o borrado. Vuelve a adjuntarlo.", "{file} was not found: it was moved or deleted. Attach it again."),
        "file_missing" => s!("{file}: no se encuentra.", "{file}: not found."),
        "file_large" => s!("{file}: es demasiado grande (máximo {max} MB).", "{file}: too large ({max} MB at most)."),
        "file_no_images" => s!("{file}: ahora no se pueden leer imágenes. Hace falta un modelo con visión y tener activada «Visión» en los ajustes.", "{file}: images cannot be read right now. You need a model with vision, and \"Vision\" turned on in the settings."),
        "file_no_documents" => s!("{file}: esta versión de Basalt no lee documentos.", "{file}: this version of Basalt cannot read documents."),
        "file_audio" => s!("{file}: Basalt todavía no lee audio con ningún modelo.", "{file}: Basalt cannot read audio yet, with any model."),
        "file_video" => s!("{file}: el chat no admite vídeos.", "{file}: the chat does not support videos."),
        "file_unknown" => s!("{file}: no es texto, imagen, PDF, Word, Excel ni PowerPoint.", "{file}: not a text, image, PDF, Word, Excel or PowerPoint file."),
        "chat_code" => s!("código", "code"),
        "chat_context" => s!("Contexto usado / total, en tokens", "Context used / total, in tokens"),
        "chat_note" => s!("{tokens} tokens · primer token en {first} s", "{tokens} tokens · first token in {first} s"),
        "chat_thinking" => s!("Razonando… {time} s", "Thinking… {time} s"),
        "chat_thought" => s!("Ha razonado {time} s", "Thought for {time} s"),
        "chat_answer_now" => s!("Responde ya", "Answer now"),
        "chat_answer_now_hint" => s!("Deja de razonar y responde con lo que ha pensado hasta ahora", "Stop thinking and answer with what it has so far"),
        "chat_effort_hint" => s!("Razonamiento: cuánto piensa el modelo antes de responder. Un nivel más alto responde mejor a lo difícil, pero tarda más. Se aplica desde el siguiente mensaje.", "Thinking: how much the model thinks before answering. A higher level does better on hard questions, but takes longer. It applies from the next message."),
        "effort_none" => s!("Rápido", "Fast"),
        "effort_none_menu" => s!("Rápido, sin razonar", "Fast, no thinking"),
        "effort_on" => s!("Razonando", "Thinking"),
        "effort_minimal" => s!("Mínimo", "Minimal"),
        "effort_low" => s!("Bajo", "Low"),
        "effort_medium" => s!("Medio", "Medium"),
        "effort_high" => s!("Alto", "High"),
        "effort_xhigh" | "effort_max" => s!("Máximo", "Max"),
        "chat_waiting" => s!("Esperando: Basalt está con otra petición…", "Waiting: Basalt is busy with another request…"),
        "chat_reading" => s!("Leyendo {read} de {total} tokens…", "Reading {read} of {total} tokens…"),
        "chat_stopped" => s!("Basalt está detenido", "Basalt is stopped"),
        "chat_testing" => s!("Test en marcha: espera a que termine", "A test is running: wait for it to finish"),
        "chat_unreachable" => s!("Basalt no responde en {address}.", "Basalt does not answer at {address}."),
        "chat_unverified" => s!("Magma no pudo verificar que Basalt escucha en {address}. Se ha detenido el envío del chat.", "Magma couldn't verify that Basalt is listening at {address}. It stopped sending the conversation."),
        "chat_cut" => s!("Se ha cortado la conexión con Basalt antes de terminar.", "The connection to Basalt was lost before it finished."),
        "chat_low_ram" => s!("Basalt ha detenido la respuesta porque casi no queda RAM libre. Cierra otros programas y vuelve a intentarlo, o baja la reserva de RAM en los ajustes.", "Basalt stopped the reply because there is hardly any free RAM left. Close other programs and try again, or lower the RAM reserve in the settings."),
        "chat_too_long" => s!(
            "La conversación ya no cabe en el contexto ({context}). Empieza un chat nuevo, acorta el mensaje o sube el contexto en los ajustes.",
            "The conversation no longer fits in the context ({context}). Start a new chat, shorten the message or raise the context in the settings."
        ),
        "chat_key" => s!("Basalt no acepta la clave de API de los ajustes.", "Basalt did not accept the API key in the settings."),
        "chat_other" => s!("Basalt no ha podido responder:", "Basalt could not answer:"),
        "view_log" => s!("Ver log", "View log"),
        "copy" => s!("Copiar", "Copy"),
        "copied" => s!("Copiado", "Copied"),
        "use" => s!("Usar", "Use"),
        "save" => s!("Guardar", "Save"),
        "cancel" => s!("Cancelar", "Cancel"),
        "choose" => s!("Elegir…", "Browse…"),
        "ok" => s!("Entendido", "Got it"),
        // sections
        "settings" => s!("Ajustes de arranque", "Launch settings"),
        "next_start" => s!("Se aplican al próximo inicio", "Applied on next start"),
        "unsupported" => s!("no soportado por esta versión de Basalt", "not supported by this Basalt version"),
        "address" => s!("Dirección", "Address"),
        "api" => s!("API", "API"),
        // menu
        "menu_show_status" => s!("Mostrar datos del servidor", "Show server data"),
        // installation
        "basalt_dir" => s!("Carpeta de Basalt", "Basalt folder"),
        "model" => s!("Modelo (.basalt)", "Model (.basalt)"),
        "log_dir" => s!("Carpeta de logs (vacío = <Basalt>/logs)", "Logs folder (empty = <Basalt>/logs)"),
        "checking" => s!("Comprobando…", "Checking…"),
        "all_ok" => s!("Todo en orden", "All good"),
        "not_found" => s!("no encontrado", "not found"),
        "tested_with" => s!("Probado con", "Tested with"),
        // tray
        "tray_copy_api" => s!("Copiar URL de la API", "Copy API URL"),
        "tray_quit_stop" => s!("Cerrar y detener Basalt", "Quit and stop Basalt"),
        "tray_quit" => s!("Cerrar", "Quit"),
        "tray_notice" => s!(
            "Basalt sigue en marcha. Magma queda en la bandeja del sistema, junto al reloj: clic para volver, clic derecho para detenerlo y cerrar.",
            "Basalt keeps running. Magma stays in the system tray, by the clock: click to come back, right-click to stop it and quit."
        ),
        // pre-start check and messages
        "pf_no_dir" => s!("No hay carpeta de Basalt configurada (Ajustes → Instalación y versiones)", "No Basalt folder set (Settings → Installation and versions)"),
        "pf_dir_missing" => s!("No existe la carpeta de Basalt", "Basalt folder not found"),
        "pf_no_exe" => s!("No encuentro bin/basalt dentro de la carpeta de Basalt", "bin/basalt not found in the Basalt folder"),
        "pf_exe_fails" => s!("El ejecutable de Basalt no responde a --version. Si le faltan Python o CUDA, se instalan desde «Versiones…»", "Basalt does not answer --version. If Python or CUDA are missing, \"Versions…\" installs them"),
        "pf_no_python" => s!("No existe el Python de Basalt", "Basalt's Python not found"),
        "pf_no_model" => s!("No hay modelo configurado", "No model set"),
        "pf_model_missing" => s!("No existe el modelo", "Model file not found"),
        "change_not_made" => s!("El cambio no se ha hecho.", "The change wasn't made."),
        "port_busy" => s!("El puerto ya está en uso", "The port is already in use"),
        "port_foreign" => s!("Magma no pudo verificar que Basalt escuchara en la dirección y el puerto configurados. Se ha cancelado el cierre.", "Magma couldn't verify that Basalt was listening at the configured address and port. Shutdown was canceled."),
        "skipped" => s!("Omitido (esta versión de Basalt no lo admite)", "Skipped (not supported by this Basalt version)"),
        "unknown_extra" => s!("Flags extra que esta versión no anuncia", "Extra flags this version does not list"),
        "busy_wait" => s!("Basalt está generando una respuesta; espero a que acabe…", "Basalt is generating a reply; waiting for it to finish…"),
        "unloading" => s!("Liberando el modelo…", "Unloading the model…"),
        "closing" => s!("Cerrando los procesos de Basalt…", "Closing Basalt's processes…"),
        "stopped_ok" => s!("Basalt detenido. VRAM y RAM liberadas.", "Basalt stopped. VRAM and RAM released."),
        "no_unload" => s!("No se pudo liberar el modelo limpiamente: el perfil de expertos puede no haberse guardado", "Could not unload cleanly: the expert profile may not have been saved"),
        "stop_failed" => s!("No se ha podido detener Basalt", "Could not stop Basalt"),
        "unload_unconfirmed" => s!("Basalt se ha detenido. Magma no pudo confirmar que se liberara el modelo.", "Basalt stopped. Magma couldn't confirm that the model was unloaded."),
        "still_listening" => s!("Algo sigue escuchando en el puerto", "Something still listens on the port"),
        "exited" => s!("Basalt terminó durante la carga", "Basalt exited while loading"),
        "end_vram" => s!(
            "Basalt se ha cerrado: el modelo no cabe en la VRAM con estos ajustes. Baja el contexto o elige una caché KV más pequeña.",
            "Basalt closed: the model does not fit in VRAM with these settings. Lower the context or choose a smaller KV cache."
        ),
        "end_memory" => s!(
            "Basalt se ha cerrado: el sistema no le ha dado la memoria que pedía. Cierra algún programa, o baja el contexto o los checkpoints.",
            "Basalt closed: the system did not give it the memory it asked for. Close some programs, or lower the context or the checkpoints."
        ),
        "end_option" => s!("Basalt no admite la opción {}. Quítala de los argumentos extra, en Ajustes → Basalt.", "Basalt does not support the option {}. Remove it from the extra arguments, in Settings → Basalt."),
        "end_says" => s!("Basalt dice:", "Basalt says:"),
        "ran_out_of_ram" => s!(
            "Basalt se ha cerrado: no quedaba RAM para terminar de cargar el modelo. Cierra algún programa y vuelve a iniciarlo.",
            "Basalt closed: there was not enough RAM left to finish loading the model. Close some programs and start it again."
        ),
        "not_running" => s!("Basalt no está en marcha", "Basalt is not running"),
        "ready" => s!("Listo", "Ready"),
        "version_differs" => s!("Versión distinta de la probada", "Version differs from the tested one"),
        // Auto / Test
        "testing" => s!("Ejecutando test", "Running test"),
        "test_running" => s!("Ejecutando test…", "Running test…"),
        "test_stop" => s!("Pulsa para detener", "Click to stop"),
        "test_measuring" => s!("midiendo", "measuring"),
        "test_unverified" => s!("Magma no pudo verificar que el servidor fuera el que inició para la prueba.", "Magma couldn't verify that the server was the one it started for the test."),
        "test_nothing" => s!("No hay nada que probar (revisa \"autotest.vary\" en el JSON)", "Nothing to test (check \"autotest.vary\" in the JSON)"),
        "test_cancelled" => s!("Test cancelado", "Test cancelled"),
        "test_all_failed" => s!("Ninguna combinación funcionó", "No combination worked"),
        "test_hint" => s!(
            "Arranca Basalt con varias combinaciones de drafter y caché KV, mide la velocidad de cada una y guarda la mejor como recomendación para el ajuste automático (la primera se repite, porque se mide con la caché del sistema aún fría). Si te sobra RAM, prueba también la tabla n-gram en ella. Las demás opciones de memoria no se miden: las calcula el ajuste automático. Tarda unos 4–5 min. Basalt tiene que estar detenido.",
            "Starts Basalt with several drafter and KV cache combinations, measures each one's speed and saves the best as the recommendation for the automatic settings (the first is repeated, since it runs with a cold system cache). With RAM to spare, it also tries the n-gram table there. The other memory options are not measured: the automatic settings calculate them. Takes about 4–5 min. Basalt must be stopped."
        ),
        // window with the results
        "results_title" => s!("Resultados del test", "Test results"),
        "results_context" => s!("contexto", "context"),
        "results_mean" => s!("media", "mean"),
        "results_code" => s!("código", "code"),
        "results_prose" => s!("texto", "prose"),
        "results_load" => s!("carga", "load time"),
        "results_units" => s!(
            "Tokens por segundo al generar código y texto: cuanto más larga la barra, más rápido. Carga: segundos hasta tener el modelo listo.",
            "Tokens per second writing code and prose: the longer the bar, the faster. Load time: seconds until the model is ready."
        ),
        "results_failed" => s!("falló", "failed"),
        "results_low_ram" => s!("no quedaba RAM libre; cierra otros programas y repite el test", "there was no free RAM left; close other programs and run the test again"),
        "results_only" => s!("Es la única que terminó.", "It is the only one that finished."),
        "results_best" => s!("Recomendada", "Recommended"),
        "results_fastest" => s!("Es la más rápida.", "It is the fastest."),
        "results_tie" => s!(
            "Hay otra algo más rápida, pero por menos del {} %, que es el margen de error del test; en ese caso se prefiere la de más precisión y el drafter de serie.",
            "Another one is slightly faster, but by less than {} %, the test's margin of error; then the more precise one and the default drafter are preferred."
        ),
        "results_changes" => s!("Cambios en tus ajustes", "Changes to your settings"),
        "results_no_changes" => s!("Ninguno: ya tienes los valores recomendados.", "None: you already have the recommended values."),
        "results_close" => s!("Cerrar sin aplicar", "Close without applying"),
        "results_apply_start" => s!("Aplicar e iniciar", "Apply and start"),
        "results_apply" => s!("Aplicar recomendados", "Apply recommended"),
        "test_needs_stop" => s!("Detén Basalt antes de lanzar el test", "Stop Basalt before running the test"),
        "auto_hint_hw" => s!("Recomendación estimada por hardware", "Recommendation estimated from hardware"),
        "auto_hint_test" => s!("Recomendación medida por el test", "Recommendation measured by the test"),
        "auto_hint_none" => s!("Aún no hay recomendación", "No recommendation yet"),
        "menu_limit" => s!("Límite de {}", "{} limit"),
        // settings view
        "settings_open" => s!("Ajustes", "Settings"),
        "settings_back" => s!("Volver", "Back"),
        "tab_basalt" => "Basalt",
        "tab_app" => s!("Aplicación", "Application"),
        "tab_install_short" => s!("Instalación", "Installation"),
        "tab_install" => s!("Instalación y versiones", "Installation and versions"),
        "limit_note" => s!("Este modelo admite hasta {max}. Recomendado en tu equipo: {best}, lo que cabe en la VRAM. Auto usa el recomendado.", "This model supports up to {max}. Recommended for your computer: {best}, which is what fits in VRAM. Auto uses the recommended one."),
        "limit_note_model" => s!("Este modelo admite hasta {max}.", "This model supports up to {max}."),
        "limit_note_all" => s!("Este modelo admite hasta {max}, y cabe entero en tu equipo.", "This model supports up to {max}, and your computer can hold all of it."),
        "sec_context_shared" => s!("Contexto al cambiar de modelo", "Context when changing models"),
        "context_own" => s!("El de cada modelo", "Each model keeps its own"),
        "context_shared" => s!("El mismo para todos", "The same for all"),
        "chat_models" => s!("Cambiar de modelo o de contexto", "Change the model or the context"),
        "chat_model_title" => s!("Modelo y contexto", "Model and context"),
        "chat_model_up_to" => s!("Hasta {max}", "Up to {max}"),
        "chat_model_best" => s!("recomendado {best}", "{best} recommended"),
        "chat_model_context" => s!("Contexto", "Context"),
        "chat_model_too_much" => s!("Puede no caber en la VRAM", "It may not fit in VRAM"),
        "chat_model_is_best" => s!("El máximo que cabe en la VRAM de tu equipo", "The most that fits in your computer's VRAM"),
        "chat_model_use_best" => s!("Usar {best}, el recomendado", "Use {best}, recommended"),
        "chat_model_too_much_hint" => s!(
            "Es más de lo recomendado en tu equipo: si la conversación llega a llenarlo, Basalt podría no poder seguir.",
            "It is more than recommended for your computer: if the conversation fills it up, Basalt may be unable to go on."
        ),
        "chat_restarting" => s!("Reiniciando Basalt", "Restarting Basalt"),
        "chat_model_restart" => s!("Reiniciar Basalt", "Restart Basalt"),
        "chat_model_note" => s!("Tarda medio minuto; el chat no se pierde", "Takes half a minute; the chat is kept"),
        "chat_model_same" => s!("Ya está en marcha así", "Already running like this"),
        "color_main" => s!("Principal", "Main"),
        "color_error" => s!("Error", "Error"),
        "color_good" => s!("Correcto", "OK"),
        "color_memory" => s!("Memoria fija", "Fixed memory"),
        "color_incognito" => s!("Incógnito", "Incognito"),
        "set_color_blind_note" => s!("Cambia los colores que se pueden confundir: el naranja y el cian de la interfaz, los errores, lo que está correcto o en uso, las barras de memoria y los cambios en archivos.\nSe eligieron simulando los tres tipos de daltonismo. Debajo se ven los que se usan ahora.", "It changes the colors that are easy to mix up: the orange and cyan of the interface, errors, what is correct or in use, the memory bars and the changes to files.\nThey were chosen by simulating the three types of color blindness. Below are the ones in use now."),
        "sec_shortcuts" => s!("Accesos directos", "Shortcuts"),
        "short_desktop" => s!("Escritorio", "Desktop"),
        "short_desktop_hint" => s!("Un icono de Magma en el escritorio", "A Magma icon on the desktop"),
        "short_start" if cfg!(target_os = "linux") => s!("Menú de aplicaciones", "Applications menu"),
        "short_start_hint" if cfg!(target_os = "linux") => s!("Magma en la lista de aplicaciones y en su buscador, con su icono", "Magma in the list of applications and in its search, with its icon"),
        "short_start" => s!("Menú Inicio", "Start menu"),
        "short_start_hint" => s!("Magma en la lista de aplicaciones y en el buscador de Windows. Desde ahí puedes anclarlo.", "Magma in the list of apps and in Windows search. You can pin it from there."),
        "short_sign_in" if cfg!(target_os = "linux") => s!("Abrir Magma al iniciar sesión", "Open Magma when you sign in"),
        "short_sign_in" => s!("Abrir Magma al iniciar Windows", "Open Magma when Windows starts"),
        "short_sign_in_hint" => s!("Se queda en la bandeja, junto al reloj. Basalt no se inicia solo.", "It stays in the tray, next to the clock. Basalt does not start by itself."),
        "short_failed" => s!("No se pudo cambiar el acceso directo", "Could not change the shortcut"),
        "tab_launch" => s!("Arranque", "Launch"),
        "launch_memory" => s!("Memoria y contexto", "Memory and context"),
        "launch_model" => s!("Modelo", "Model"),
        "launch_server" => s!("Servidor", "Server"),
        "auto_long" => s!("Ajuste automático", "Automatic settings"),
        "mode_simple" => s!("Sencillo", "Simple"),
        "mode_detailed" => s!("Detallado", "Detailed"),
        "mode_simple_about" => s!("Para usar IA en tu equipo sin complicaciones. Magma elige los ajustes por ti.", "To use AI on your computer without complications. Magma chooses the settings for you."),
        "mode_detailed_about" => s!("Para quien quiere tener el control: la memoria, el contexto y el rendimiento, siempre a la vista.", "For those who want to be in control: memory, context and performance, always in sight."),
        "sec_window" => s!("En la ventana principal", "In the main window"),
        "sec_start" => s!("Al iniciar", "At startup"),
        "sec_state" => s!("Estado", "Status"),
        "sec_language" => s!("Idioma", "Language"),
        "lang_auto" => s!("Automático (sistema)", "Automatic (system)"),
        "sec_config" => s!("Fichero de configuración", "Settings file"),
        "open" => s!("Abrir", "Open"),
        "install_locked" => s!("Detén Basalt para cambiar la instalación.", "Stop Basalt to change the installation."),
        "about_app" => s!(
            "© 2026 Alejandro Gil Segura, licencia GPL-3.0. No oficial ni afiliada a Basalt.",
            "© 2026 Alejandro Gil Segura, GPL-3.0 license. Unofficial, not affiliated with Basalt."
        ),
        "about_basalt" => s!(
            "© 2026 Jesús Gulfo, licencia MIT. El nombre y el icono de Basalt le pertenecen.",
            "© 2026 Jesús Gulfo, MIT license. The Basalt name and icon belong to its author."
        ),
        // groups of options and extra arguments
        "group_memory" => s!("Memoria y expertos", "Memory and experts"),
        "group_conversation" => s!("Conversaciones", "Conversations"),
        "group_server" => s!("Servidor", "Server"),
        "group_gpu" => s!("Varias GPU", "Multiple GPUs"),
        "amount_all" => s!("todo", "all"),
        "amount_hint" => s!(
            "Escribe la cantidad exacta. En gris, la que usa Basalt por defecto: vuelve a ella borrando el texto o con doble clic en la barra.",
            "Type the exact amount. In grey, Basalt's default: go back to it by clearing the text or double-clicking the bar."
        ),
        "by_default" => s!("por defecto", "default"),
        "extra_args" => s!("Argumentos extra", "Extra arguments"),
        "extra_args_hint" => s!("Cualquier otra opción de Basalt, como se escribe en la consola", "Any other Basalt option, as typed in the console"),
        "extra_args_note" => s!(
            "Cualquier otra opción de Basalt, tal como se escribe en la consola. Comillas para las rutas con espacios. Se aplican al próximo inicio.",
            "Any other Basalt option, as typed in the console. Use quotes for paths with spaces. Applied on next start."
        ),
        "extra_repeated" => s!("Ya está en los ajustes; quítalo de un sitio", "Already in the settings; remove it from one place"),
        "exposed" => s!("Red local sin clave de API", "Local network, no API key"),
        "exposed_hint" => s!(
            "Sin clave de API, cualquiera de tu red puede usar Basalt. Pulsa para ponerla en los ajustes.",
            "Without an API key, anyone on your network can use Basalt. Click to set one in the settings."
        ),
        // memory
        "memory" => s!("Memoria", "Memory"),
        "menu_show_memory" => s!("Mostrar el uso de memoria", "Show memory use"),
        "mem_loading" => s!("calculando…", "calculating…"),
        "mem_no_model" => s!(
            "Elige un modelo para ver cuánto ocupará.",
            "Choose a model to see how much it will take."
        ),
        "mem_no_gpu" => s!("No se ha podido leer la memoria de la GPU.", "Could not read the GPU memory."),
        "mem_several_gpus" => s!("Con varias GPU no se calcula.", "Not calculated with multiple GPUs."),
        "mem_ssd_hint" => s!("Expertos del modelo que no caben ni en la GPU ni en la RAM y se leen del SSD, sobre el total de expertos. Cuantos menos, más rápido. No es la capacidad del disco.", "Experts of the model that do not fit on the GPU or in RAM and are read from the SSD, out of all its experts. The fewer, the faster. It is not the capacity of the disk."),
        "mem_estimate" => s!("estimación", "estimate"),
        "mem_learned" => s!("estimación ajustada a tu equipo", "estimate adjusted to your computer"),
        "mem_live" => s!("en tiempo real", "live"),
        "mem_measured" => s!("según Basalt", "reported by Basalt"),
        "mem_others" => s!("Otros", "Others"),
        "mem_fixed" => s!("Fijo", "Fixed"),
        "mem_experts" => s!("Expertos", "Experts"),
        "mem_kv" => s!("Conversación", "Conversation"),
        "mem_free" => s!("Libre", "Free"),
        "mem_tight" => s!(
            "Los expertos caben muy justos: puede que alguno quede en el SSD.",
            "The experts barely fit: a few may stay on the SSD."
        ),
        "mem_hint" => s!("Fijo: lo que Basalt ocupa siempre. Expertos: las partes del modelo que se reparten entre la GPU (lo más rápido), la RAM y el SSD (lo más lento). Conversación: con el contexto lleno; en la GPU, mientras no se llena, ese sitio lo usan los expertos.", "Fixed: what Basalt always takes up. Experts: the parts of the model split between the GPU (fastest), RAM and the SSD (slowest). Conversation: with the context full; on the GPU, the experts use that space until it fills up."),
        "mem_ctx" => s!("En la VRAM solo caben unos {}K tokens", "Only about {}K tokens fit in VRAM"),
        "mem_ctx_help" => s!(
            "El contexto elegido no cabe entero en la GPU: al llegar a esa cantidad, Basalt no podrá seguir. Reduce el contexto, usa una caché KV más pequeña (nvfp4) o baja «KV en VRAM» a 32K para guardar el resto en la RAM, que es más lento.",
            "The chosen context does not fit on the GPU: once it reaches that size, Basalt cannot go on. Reduce the context, use a smaller KV cache (nvfp4), or lower \"KV in VRAM\" to 32K to keep the rest in RAM, which is slower."
        ),
        "mem_missing" => s!("El modelo no cabe en la VRAM: faltan {} GB", "The model does not fit in VRAM: {} GB short"),
        "mem_missing_help" => s!(
            "La parte del modelo que tiene que estar siempre en la GPU ya es mayor que la memoria libre. Cierra programas que usen la GPU, baja la reserva de VRAM o elige un modelo más pequeño.",
            "The part of the model that must always be on the GPU is already bigger than the free memory. Close programs that use the GPU, lower the VRAM reserve or choose a smaller model."
        ),
        "mem_no_ram" => s!("El modelo no cabe en la RAM: faltan {} GB", "The model does not fit in RAM: {} GB short"),
        "mem_no_ram_help" => s!(
            "Este modelo no puede leer del SSD lo que no cabe en la memoria, y Basalt no arrancaría. Cierra programas, baja el contexto o elige otro modelo.",
            "This model cannot read from the SSD what does not fit in memory, and Basalt would not start. Close programs, lower the context or choose another model."
        ),
        "mem_ram_short" => s!("La RAM va muy justa", "RAM is very tight"),
        "mem_ram_short_help" => s!(
            "Arranca, pero si otro programa necesita memoria, Basalt cortará las respuestas. Cierra programas, baja el contexto o elige otro modelo.",
            "It starts, but if another program needs memory, Basalt will cut its replies short. Close programs, lower the context or choose another model."
        ),
        "mem_kv_needless" => s!("La conversación cabe entera en la VRAM", "The whole conversation fits in VRAM"),
        "mem_kv_needless_help" => s!(
            "Ahora parte de ella va a la RAM y eso la hace más lenta: en las pruebas, entre un 20 y un 35 %. Pon «KV en VRAM» en «todo» (doble clic en la barra) o pulsa «Ajuste automático».",
            "Part of it now goes to RAM, which is slower: 20 to 35 % in our measurements. Set \"KV in VRAM\" to \"all\" (double-click the bar) or press \"Automatic settings\"."
        ),
        "mem_kv_unknown" => s!("Falta saber cuánto ocupa la conversación", "The size of the conversation is not known yet"),
        "mem_kv_unknown_help" => s!(
            "Basalt no documenta cuánto ocupa la conversación en este modelo. La app lo sabrá tras el primer inicio y ajustará las barras.",
            "Basalt does not document how much memory the conversation takes with this model. The app will know after the first start and adjust the bars."
        ),
        // models to download
        "models_open" => s!("Descargar modelos…", "Download models…"),
        "models_title" => s!("Modelos", "Models"),
        "models_help" => s!(
            "Modelos de Basalt publicados en Hugging Face. Pulsa en el nombre para ver su página, con la descripción y la licencia.\n\
            \n\
            • Encaja: el modelo va a la GPU y a la RAM. La tabla que traen algunos se consulta en el SSD: no ocupa memoria.\n\
            • Justo: funciona, pero lee una parte del SSD, que es más lento, o necesita un contexto más corto.\n\
            • No cabe: falta VRAM o RAM para lo que no puede leerse del SSD, o más de la mitad se leería de él.\n\
            • MoE: en cada token solo trabaja una parte del modelo, los parámetros activos (en miles de millones, B): cuantos menos, más rápido. Lo que no cabe en la GPU puede ir a la RAM.\n\
            • Denso: trabaja el modelo entero y tiene que caber en la GPU.\n\
            • Comunidad: no lo publica el autor de Basalt, pero su documentación lo enlaza.\n\
            \n\
            Es una estimación con la memoria libre de ahora y tus ajustes. Cada fichero se comprueba al terminar, y puedes pausar y seguir otro día.",
            "Basalt models published on Hugging Face. Click a name to see its page, with the description and the license.\n\
            \n\
            • Fits: the model goes on the GPU and in RAM. The table some have is looked up on the SSD: it takes no memory.\n\
            • Tight: it works, but part of it is read from the SSD, which is slower, or it needs a shorter context.\n\
            • Too big: there is not enough VRAM or RAM for what cannot be read from the SSD, or more than half would be read from it.\n\
            • MoE: only part of the model works on each token, the active parameters (in billions, B): the fewer, the faster. What does not fit on the GPU can go in RAM.\n\
            • Dense: the whole model works, and it has to fit on the GPU.\n\
            • Community: not published by Basalt's author, but its documentation links to it.\n\
            \n\
            It is an estimate based on the memory free right now and your settings. Every file is verified at the end, and you can pause and continue another day."
        ),
        "models_community" => s!("comunidad", "community"),
        "models_loading" => s!("Buscando modelos en Hugging Face…", "Looking for models on Hugging Face…"),
        "models_error" => s!("No se pudo leer la lista de modelos", "Could not read the list of models"),
        "models_none" => s!("Ningún modelo cabe en este equipo.", "No model fits on this computer."),
        "models_retry" => s!("Reintentar", "Try again"),
        "models_unknown_pc" => s!("No se ha podido leer la memoria del equipo", "Could not read the computer's memory"),
        "models_free" => s!("libres", "free"),
        "models_fits" => s!("Encaja", "Fits"),
        "models_tight" => s!("Justo", "Tight"),
        "models_no" => s!("No cabe", "Too big"),
        "models_why_gpu" => s!("Entero en la GPU", "All of it on the GPU"),
        "models_why_gpu_rest" => s!("En la GPU", "On the GPU"),
        "models_why_table" => s!("; aparte, una tabla de {} en el SSD", "; plus a {} table on the SSD"),
        "models_why_ram" => s!("Entre la GPU y la RAM", "Split between the GPU and RAM"),
        "models_why_tight" => s!("Entre la GPU y la RAM, muy justo", "Split between the GPU and RAM, barely"),
        "models_why_ssd" => s!("Unos {} GB se leerían del SSD", "About {} GB would be read from the SSD"),
        "models_why_context" => s!("Con un contexto de hasta {}K", "With a context of up to {}K"),
        "models_why_no_ram" => s!("Faltan {} GB de RAM", "{} GB more RAM needed"),
        "models_why_vram" => s!("Faltan {} GB de VRAM", "{} GB more VRAM needed"),
        "models_page" => s!("Ver su página en Hugging Face", "View on Hugging Face"),
        "models_folder" => s!("Carpeta…", "Folder…"),
        "models_show_all" => s!("Ver también los que no caben", "Also show the ones that do not fit"),
        "models_download" => s!("Descargar", "Download"),
        "models_resume" => s!("Reanudar", "Resume"),
        "models_pause" => s!("Pausar", "Pause"),
        "models_delete" => s!("Borrar", "Delete"),
        "models_delete_hint" => s!("Borrar del disco", "Delete from disk"),
        "models_delete_stop" => s!("Basalt lo está usando: detenlo antes de borrarlo", "Basalt is using it: stop it before deleting it"),
        "models_delete_ask_selected" => s!("¿Borrar el modelo elegido? Se liberan {}.", "Delete the selected model? It frees {}."),
        "models_delete_next" => s!("Quedará elegido {}.", "{} will be selected."),
        "models_delete_last" => s!("No quedará ninguno.", "None will be left."),
        "models_none_selected" => s!("No hay ningún modelo elegido: usa uno de la lista o descárgalo para poder iniciar Basalt.", "No model is selected: use one from the list, or download one, to start Basalt."),
        "models_delete_ask" => s!("¿Borrar del disco? Se liberan {}", "Delete from disk? It frees {}"),
        "models_delete_failed" => s!("No se pudo borrar", "Could not delete"),
        "models_keep" => s!("Conservar", "Keep"),
        "models_use" => s!("Usar", "Use"),
        "models_use_hint" => s!(
            "Pasa a ser el modelo de Basalt. Los ajustes que no valgan para él vuelven a su valor por defecto; los del modelo actual se guardan para cuando vuelvas a usarlo.",
            "It becomes Basalt's model. Settings that do not suit it go back to their default; those of the current model are kept for when you use it again."
        ),
        "models_use_wait" => s!("Espera a que Basalt termine de arrancar, de detenerse o el test", "Wait for Basalt to finish starting, stopping or testing"),
        "models_switch" => s!("Cambiar", "Change"),
        "models_switch_ask" => s!("Basalt se reiniciará con él. Si está respondiendo, la respuesta se cortará.", "Basalt will restart with it. If it is answering, the reply will be cut short."),
        "first_title" => s!("Primera vez con {}", "First time with {}"),
        "first_text" => s!(
            "Antes de iniciarlo puedes hacer un test: prueba varias combinaciones de ajustes en este equipo y recomienda la más rápida. Tarda unos 5 minutos y se puede cancelar.",
            "Before starting it you can run a test: it tries several combinations of settings on this computer and recommends the fastest one. It takes about 5 minutes, and you can cancel it."
        ),
        "first_close_apps" => s!(
            "Cierra las aplicaciones que no vayas a usar mientras tengas Basalt abierto: cuanta más memoria libre haya, mejor irá el modelo.",
            "Close the apps you will not use while Basalt is open: the more free memory there is, the better the model runs."
        ),
        "first_ram" => s!("RAM libre ahora: {free} de {total} GB", "Free RAM now: {free} of {total} GB"),
        "first_restart" => s!("Basalt se reiniciará. Si está respondiendo, la respuesta se cortará.", "Basalt will restart. If it is answering, the reply will be cut short."),
        "first_test" => s!("Hacer el test", "Run the test"),
        "first_start" => s!("Iniciar sin test", "Start without it"),
        "switch_title" => s!("¿Cambiar de modelo?", "Change the model?"),
        "switch_text" => s!("Basalt se reiniciará con {}. Si está respondiendo, la respuesta se cortará.", "Basalt will restart with {}. If it is answering, the reply will be cut short."),
        "models_in_use" => s!("En uso", "In use"),
        "models_selected" => s!("Elegido", "Selected"),
        "models_moe" => s!("MoE", "MoE"),
        "models_dense" => s!("Denso", "Dense"),
        "models_active" => s!("{a} activos de {b}", "{a} active of {b}"),
        "models_total" => s!("{b} parámetros", "{b} parameters"),
        "models_one" => s!("Se descarga uno a la vez", "One download at a time"),
        "models_checking" => s!("Comprobando lo descargado…", "Verifying the download…"),
        "connecting" => s!("Conectando…", "Connecting…"),
        "models_of" => s!("{a} de {b}", "{a} of {b}"),
        "models_paused" => s!("en pausa", "paused"),
        "models_different" => s!("En la carpeta hay otra versión de este fichero; se sustituirá", "The folder has a different version of this file; it will be replaced"),
        "models_no_space" => s!("Faltan {} libres en el disco", "{} more free disk space needed"),
        "models_failed" => s!("No se pudo descargar", "Could not download"),
        // versions of Basalt
        "ver_open" => s!("Versiones y actualizaciones…", "Versions and updates…"),
        "ver_open_hint" => s!("Busca versiones nuevas de Magma y de Basalt", "Looks for new versions of Magma and Basalt"),
        "ver_title" => s!("Versiones y actualizaciones", "Versions and updates"),
        "ver_help" => s!(
            "Magma se descarga y, al pulsar «Actualizar», se reinicia con la versión nueva; si Basalt está en marcha, sigue en marcha.\n\
            \n\
            Las versiones de Basalt se instalan una al lado de otra, y puedes volver a una anterior cuando quieras: tus ajustes no cambian.\n\
            \n\
            • Instalar: descarga esa versión y, si faltan, el Python y las librerías de CUDA que necesita. Se comprueba que arranca antes de darla por instalada. Puedes hacerlo con Basalt en marcha.\n\
            • Usar: pasa a ser la versión de Basalt. Si está en marcha, se reinicia con ella.\n\
            • Borrar: solo la carpeta de esa versión; nunca la que se usa, ni una que tenga dentro tus modelos.\n\
            \n\
            Python y CUDA se guardan una sola vez para todas, en la carpeta «env», sin instalar nada en el sistema.",
            "Magma is downloaded and, when you click \"Update\", it restarts with the new version; Basalt keeps running if it is running.\n\
            \n\
            Versions of Basalt are installed side by side, and you can go back to an earlier one at any time: your settings do not change.\n\
            \n\
            • Install: downloads that version and, if they are missing, the Python and the CUDA libraries it needs. It is checked to start before it counts as installed. You can do it while Basalt runs.\n\
            • Use: it becomes your Basalt version. If Basalt is running, it restarts with it.\n\
            • Delete: only the folder of that version; never the one in use, nor one with your models inside.\n\
            \n\
            Python and CUDA are stored only once for all of them, in the \"env\" folder, without installing anything in the system."
        ),
        "ver_installing" => s!("Instalando Basalt", "Installing Basalt"),
        "ver_installing_short" => s!("Instalando", "Installing"),
        "ver_new" => s!("nueva", "new"),
        "ver_date" => s!("Publicada el", "Published on"),
        "ver_page" => s!("Ver su página en GitHub", "View on GitHub"),
        "ver_install" => s!("Instalar", "Install"),
        "ver_current" => s!("Elegida", "Selected"),
        "ver_use_hint" => s!("Pasa a ser la versión de Basalt, con los mismos ajustes", "It becomes your Basalt version, with the same settings"),
        "ver_switch_ask" => s!("Basalt se reiniciará con ella. Si está respondiendo, la respuesta se cortará.", "Basalt will restart with it. If it is answering, the reply will be cut short."),
        "ver_delete_ask_venv" => s!("¿Borrar del disco, con el Python que tiene dentro? Se liberan {}", "Delete from disk, along with the Python inside it? It frees {}"),
        "ver_lost" => s!("No admite ajustes que usas", "It does not support some settings you use"),
        "ver_not_ready" => s!("Está en la carpeta, pero le falta el Python o CUDA que necesita", "It is in the folder, but the Python or CUDA it needs is missing"),
        "ver_needs" => s!("Se descargan como mucho:", "Download, at most:"),
        "ver_unpack" => s!("Descomprimiendo…", "Unpacking…"),
        "ver_msvc" => s!("Descargando el runtime de Visual C++…", "Downloading the Visual C++ runtime…"),
        "ver_python" => s!("Preparando su Python…", "Preparing its Python…"),
        "ver_check" => s!("Comprobando que arranca…", "Checking that it starts…"),
        "ver_failed" => s!("No se pudo instalar", "Could not install"),
        "ver_no_start" => s!("Descargada, pero no arranca en este equipo", "Downloaded, but it does not start on this computer"),
        "ver_belongings" => s!("No se borra: tiene dentro algo tuyo", "Not deleted: it has files of yours inside"),
        "ver_show_all" => s!("Ver también las antiguas", "Also show older ones"),
        "ver_notes" => s!("Novedades de {}", "What's new in {}"),
        "ver_upgrading" => s!("Cambios al actualizar", "Changes when updating"),
        "ver_issues" => s!("Problemas conocidos", "Known issues"),
        "ver_highlights" => s!("Lo más destacado", "Highlights"),
        "ver_good_to_know" => s!("Conviene saber", "Good to know"),
        "ver_all_notes" => s!("Ver todos los cambios en GitHub", "See all changes on GitHub"),
        // first installation
        "setup_title" => s!("Instalar Basalt", "Install Basalt"),
        "setup_go_on" => s!("Seguir con la instalación", "Continue the installation"),
        "setup_see" => s!("Pulsa para ver cómo va", "Click to see the progress"),
        "sec_setup" => s!("Instalación inicial", "First installation"),
        "setup_open" => s!("Abrir asistente…", "Open setup…"),
        "setup_open_hint" => s!("Instala Basalt y un modelo paso a paso", "Installs Basalt and a model step by step"),
        "setup_help" => s!(
            "Deja Basalt funcionando desde cero, sin permisos de administrador y sin instalar nada en el sistema: todo va a la carpeta que elijas.\n\
            \n\
            • Basalt: la última versión, de su página de GitHub.\n\
            • Python y CUDA: los que Basalt necesita, solo para él. Las librerías de CUDA se descargan de NVIDIA en PyPI, con su licencia.\n\
            • Modelo: de Hugging Face. Se propone el que mejor va en este equipo; luego puedes descargar más.\n\
            • Ajustes: los que pondría «Ajuste automático» para ese modelo.\n\
            \n\
            Puedes pausarla o cerrar cuando quieras: al volver sigue donde se quedó. Cancelar borra lo que haya descargado.",
            "Gets Basalt running from scratch, without administrator rights and without installing anything in the system: everything goes to the folder you choose.\n\
            \n\
            • Basalt: the latest version, from its GitHub page.\n\
            • Python and CUDA: the ones Basalt needs, used only by it. The CUDA libraries are downloaded from NVIDIA on PyPI, with their license.\n\
            • Model: from Hugging Face. The one that best suits this computer is suggested; you can download more later.\n\
            • Settings: the ones \"Automatic settings\" would choose for that model.\n\
            \n\
            You can pause or close it at any time: when you come back, it continues where it left off. Canceling deletes what it has downloaded."
        ),
        "setup_1" => s!("Paso 1 de 5: qué tiene este equipo y dónde se instala", "Step 1 of 5: what this computer has and where to install"),
        "setup_2" => s!("Paso 2 de 5: con qué modelo empezar", "Step 2 of 5: which model to start with"),
        "setup_3" => s!("Paso 3 de 5: cómo quieres usar Magma", "Step 3 of 5: how you want to use Magma"),
        "setup_4" => s!("Paso 4 de 5: cómo quieres abrir Magma", "Step 4 of 5: how you want to open Magma"),
        "setup_mode_later" => s!("Puedes cambiarlo cuando quieras en Ajustes → Aplicación.", "You can change it at any time in Settings → Application."),
        "setup_going" => s!("Paso 5 de 5: puedes cerrar esta ventana, sigue en segundo plano", "Step 5 of 5: you can close this window, it continues in the background"),
        "setup_stopped" => s!("Está a medias: sigue donde se quedó", "Half done: it continues where it left off"),
        "setup_failed" => s!("No ha podido terminar. Lo que ya está hecho no se repite.", "It could not finish. What is already done will not be repeated."),
        "setup_done" => s!("Listo: Basalt está en marcha. El test mide qué ajustes van más rápido aquí; tarda unos minutos.", "Done: Basalt is running. The test measures which settings are fastest here; it takes a few minutes."),
        "setup_computer" => s!("Este equipo", "This computer"),
        "setup_gpu" => s!("Tarjeta", "Graphics card"),
        "setup_driver" => s!("Driver", "Driver"),
        "setup_system" => s!("Sistema", "System"),
        "setup_cpu" => s!("Procesador", "Processor"),
        "setup_ram" => s!("RAM", "RAM"),
        "setup_no_gpu" => s!("No se encuentra ninguna tarjeta NVIDIA. Si tienes una, instala su driver y vuelve a abrir esta ventana.", "No NVIDIA card was found. If you have one, install its driver and open this window again."),
        "setup_old_gpu" => s!("Basalt solo funciona con tarjetas Blackwell: la serie RTX 50 y las profesionales de su generación.", "Basalt only works with Blackwell cards: the RTX 50 series and the professional cards of that generation."),
        "setup_ada_gpu" => s!(
            "Basalt solo funciona con tarjetas Blackwell (serie RTX 50). Para la tuya, una Ada (serie RTX 40), hay una versión no oficial, Basalt-Ada, que Magma todavía no instala.",
            "Basalt only works with Blackwell cards (RTX 50 series). For yours, an Ada card (RTX 40 series), there is an unofficial version, Basalt-Ada, which Magma cannot install yet."
        ),
        "setup_see_ada" => s!("Ver la página de Basalt-Ada", "View the Basalt-Ada page"),
        "setup_old_driver" => s!("Basalt necesita el driver 580 o uno posterior.", "Basalt needs driver 580 or later."),
        "setup_old_driver_linux" => s!(
            "Basalt necesita el driver 580.95.05 o uno posterior. Actualízalo con los paquetes de tu distribución.",
            "Basalt needs driver 580.95.05 or later. Update it with the packages of your distribution."
        ),
        "setup_loop_driver" => s!(
            "Con los drivers 615 anteriores al 615.71.09, Basalt repite la respuesta sin fin. Actualízalo con los paquetes de tu distribución.",
            "With the 615 drivers before 615.71.09, Basalt repeats its reply without end. Update it with the packages of your distribution."
        ),
        "setup_old_linux" => s!(
            "Basalt necesita un Linux con glibc 2.38 o posterior, como Ubuntu 24.04 o Debian 13.",
            "Basalt needs a Linux with glibc 2.38 or later, such as Ubuntu 24.04 or Debian 13."
        ),
        "setup_old_windows" => s!("Basalt necesita Windows 10 1903 o posterior.", "Basalt needs Windows 10 1903 or later."),
        "setup_no_avx2" => s!("Basalt necesita un procesador con AVX2.", "Basalt needs a processor with AVX2."),
        "setup_get_driver" => s!("Descargar el driver de la página de NVIDIA", "Download the driver from NVIDIA's website"),
        "setup_folder" => s!("Carpeta", "Folder"),
        "setup_folder_hint" => s!("Ahí quedará todo: Basalt, su Python, CUDA, los modelos y los logs.", "Everything goes there: Basalt, its Python, CUDA, the models and the logs."),
        "setup_folder_bad" => s!("No se puede escribir en esa carpeta", "Cannot write to that folder"),
        "setup_here" => s!("Ya tiene Basalt {}: se usará.", "It already has Basalt {}: it will be used."),
        "setup_have" => s!("Ya lo tengo…", "I already have it…"),
        "setup_next" => s!("Siguiente", "Next"),
        "setup_back" => s!("Atrás", "Back"),
        "setup_resume" => s!("Seguir", "Continue"),
        "setup_undo" => s!("Cancelar…", "Cancel…"),
        "setup_undo_yes" => s!("Cancelar y borrar", "Cancel and delete"),
        "setup_undo_all" => s!(
            "¿Cancelar la instalación? Se borra lo que ha descargado ({}): Basalt, Python, CUDA y el modelo. Lo demás de la carpeta se queda.",
            "Cancel the installation? What it has downloaded ({}) will be deleted: Basalt, Python, CUDA and the model. Everything else in the folder stays."
        ),
        "setup_undo_model" => s!(
            "¿Cancelar la instalación? Se borra lo que ha descargado del modelo ({}). El Basalt que ya tenías se queda.",
            "Cancel the installation? What it has downloaded of the model ({}) will be deleted. The Basalt you already had stays."
        ),
        "setup_undoing" => s!("Cancelando y borrando lo descargado…", "Canceling and deleting the downloads…"),
        "setup_best" => s!("recomendado", "recommended"),
        "setup_have_it" => s!("ya descargado", "already downloaded"),
        "setup_half" => s!("a medias", "half downloaded"),
        "setup_all" => s!("Ver todos los que caben", "Show all that fit"),
        "setup_licence" => s!("Página y licencia de {}", "Page and license of {}"),
        "setup_basalt_all" => s!("Basalt, Python y CUDA", "Basalt, Python and CUDA"),
        "setup_the_model" => s!("Modelo", "Model"),
        "setup_disk" => s!("Libre en el disco", "Free disk space"),
        "setup_commit" => s!(
            "Con este modelo, a Windows podrían faltarle unos {} GB de memoria virtual y Basalt podría cerrarse. Si pasa, aumenta el archivo de paginación (Sistema → Configuración avanzada → Rendimiento).",
            "With this model, Windows could be about {} GB of virtual memory short and Basalt could close. If it happens, make the page file larger (System → Advanced settings → Performance)."
        ),
        "setup_go" => s!("Descargar e instalar", "Download and install"),
        "setup_go_local" => s!("Preparar e iniciar", "Prepare and start"),
        "setup_no_network" => s!("No se pudo consultar por Internet", "Could not connect to the Internet"),
        "setup_stop_first" => s!("Detén Basalt antes de seguir.", "Stop Basalt before continuing."),
        "setup_python" => s!("Python y CUDA", "Python and CUDA"),
        "setup_settings" => s!("Ajustes", "Settings"),
        "setup_kv" => s!("KV", "KV"),
        "setup_port" => s!("puerto", "port"),
        "setup_start" => s!("Arranque de prueba", "Trial start"),
        "setup_test" => s!("Hacer el test", "Run the test"),
        // updates of the app
        "upd_at_start" => s!("Buscar actualizaciones de Magma y Basalt", "Check for Magma and Basalt updates"),
        "upd_to_date" => s!("Al día", "Up to date"),
        "upd_new" => s!("Nueva:", "New:"),
        "upd_latest" => s!("Tienes la última versión.", "You have the latest version."),
        "upd_check_failed" => s!("No se pudo comprobar", "Could not check for updates"),
        "upd_available" => s!("Disponible:", "Available:"),
        "upd_click_see" => s!("Pulsa para ver qué hay de nuevo e instalarlo", "Click to see what's new and install it"),
        "upd_downloading" => s!("Descargando", "Downloading"),
        "upd_failed" => s!("No se pudo actualizar", "Could not update"),
        "upd_ready" => s!("Descargada la versión", "Downloaded version"),
        "upd_ready_hint" => s!("al actualizar, se reinicia; Basalt no se detiene", "updating restarts Magma; Basalt keeps running"),
        "upd_restart_short" => s!("Actualizar", "Update"),
        "upd_you_have" => s!("Tienes la {}", "You have {}"),
        "upd_restart_hint" => s!("Pulsa para reiniciar la app con ella; si Basalt está en marcha, sigue en marcha", "Click to restart the app with it; if Basalt is running, it keeps running"),
        "upd_wait" => s!(
            "Se puede instalar cuando Basalt termine de arrancar, de detenerse o el test",
            "It can be installed once Basalt finishes starting, stopping or testing"
        ),
        "upd_download" => s!("Descargar", "Download"),
        _ => "?",
    }
}
