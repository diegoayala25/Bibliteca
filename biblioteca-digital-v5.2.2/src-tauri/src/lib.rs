pub mod commands;
pub mod db;
pub mod eventos;
pub mod importer;
pub mod jobs;
pub mod scrapers;
pub mod secretos;
pub mod storage;
pub mod sync_progreso;
pub mod telegram;
pub mod tts;
pub mod watcher;

use commands::AppState;
use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let db_path = data_dir.join("biblioteca.db");

            let pool = db::init_pool(&db_path).expect("no se pudo inicializar la base de datos");

            // Recuperación tras cierre forzado: reconcilia reorganizaciones
            // que quedaron a medias y borra temporales de importaciones rotas.
            if let Ok(conn) = pool.get() {
                match importer::diario::recuperar_pendientes(&conn) {
                    Ok(n) if n > 0 => {
                        eprintln!("[recuperacion] {n} rutas corregidas tras un cierre inesperado")
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("[recuperacion] no se pudo reconciliar el diario: {e}"),
                }
                if let Ok(mut stmt) = conn.prepare("SELECT ruta_absoluta FROM carpetas_vigiladas") {
                    if let Ok(filas) = stmt.query_map([], |r| r.get::<_, String>(0)) {
                        for ruta in filas.flatten() {
                            importer::diario::limpiar_temporales(std::path::Path::new(&ruta));
                        }
                    }
                }
            }

            let secretos = std::sync::Arc::new(
                secretos::Secretos::cargar_o_crear(&data_dir)
                    .expect("no se pudo preparar el cifrado de secretos"),
            );
            let estado_telegram = std::sync::Arc::new(telegram::EstadoTelegram::default());

            // Reanuda automáticamente la conexión de Telegram si el usuario
            // ya la había configurado en una sesión anterior.
            if let Ok(conn) = pool.get() {
                let valor_guardado: Option<String> = conn
                    .query_row(
                        "SELECT valor FROM configuracion WHERE clave = 'telegram_token'",
                        [],
                        |r| r.get(0),
                    )
                    .ok();
                // Descifra; si estaba en texto plano (versiones anteriores) lo
                // migra a cifrado en el acto.
                let token_guardado: Option<String> = valor_guardado.and_then(|v| {
                    let (claro, era_plano) = secretos.descifrar(&v)?;
                    if era_plano {
                        if let Ok(c) = secretos.cifrar(&claro) {
                            let _ = conn.execute(
                                "UPDATE configuracion SET valor = ?1 WHERE clave = 'telegram_token'",
                                rusqlite::params![c],
                            );
                        }
                    }
                    Some(claro)
                });
                if let Some(token) = token_guardado {
                    let app_handle = app.handle().clone();
                    let pool_clonado = pool.clone();
                    let estado_clonado = estado_telegram.clone();
                    let carpeta_descargas = data_dir.join("telegram_descargas");
                    tauri::async_runtime::spawn(async move {
                        match telegram::validar_token(&token).await {
                            Ok(username) => {
                                *estado_clonado.token.lock().unwrap() = Some(token.clone());
                                *estado_clonado.bot_username.lock().unwrap() = Some(username);
                                telegram::iniciar_polling(
                                    app_handle,
                                    pool_clonado,
                                    estado_clonado,
                                    token,
                                    carpeta_descargas,
                                );
                            }
                            Err(e) => {
                                eprintln!("[telegram] no se pudo reanudar la sesión guardada: {e}")
                            }
                        }
                    });
                }
            }

            // Arranca un watcher para cada carpeta con sync activo. Antes
            // esto nunca pasaba: la función existía pero nada la llamaba,
            // así que agregar un archivo a mano a una carpeta ya
            // importada no se detectaba hasta el próximo "+ Añadir"
            // manual.
            let watchers = watcher::GestorWatchers::default();
            watchers.sincronizar(app.handle(), &pool);

            let jobs = jobs::JobManager::nuevo(pool.clone(), app.handle().clone());
            if let Ok(n) = jobs.recuperar_huerfanos() {
                if n > 0 {
                    eprintln!("[jobs] {n} trabajo(s) de una sesión anterior marcados como fallidos");
                }
            }

            app.manage(AppState {
                pool,
                db_path,
                tts: tts::motor_nativo::EstadoTts::new(),
                telegram: estado_telegram,
                watchers,
                secretos,
                jobs,
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::obtener_arbol,
            commands::progreso_biblioteca,
            commands::buscar,
            commands::actualizar_progreso,
            commands::abrir_archivo,
            commands::revelar_archivo,
            commands::registrar_progreso_con_total,
            commands::establecer_total_paginas,
            commands::buscar_metadatos_externos,
            commands::aplicar_metadatos_obra,
            commands::preparar_texto_tts,
            commands::exportar_biblioteca,
            commands::importar_biblioteca,
            commands::anadir_carpeta,
            commands::anadir_archivos,
            commands::obtener_info_app,
            commands::leer_archivo_bytes,
            commands::tamano_archivo,
            commands::leer_rango_archivo,
            commands::leer_paginas_comic,
            commands::listar_paginas_comic,
            commands::leer_pagina_comic,
            commands::eliminar_archivo,
            commands::verificar_integridad,
            commands::relocalizar_faltantes,
            commands::listar_papelera,
            commands::restaurar_de_papelera,
            commands::vaciar_papelera,
            commands::eliminar_obra,
            commands::listar_etiquetas,
            commands::asignar_etiqueta,
            commands::quitar_etiqueta,
            commands::guardar_portada_generada,
            commands::actualizar_metadatos_manual,
            commands::actualizar_sync_carpeta,
            commands::actualizar_reorganizar_automatico,
            commands::obtener_config_sync,
            commands::configurar_carpeta_sync,
            commands::sincronizar_progreso,
            commands::tts_nativo_disponible,
            commands::hablar_tts_nativo,
            commands::detener_tts_nativo,
            commands::obtener_modelo_piper,
            commands::establecer_modelo_piper,
            commands::descargar_voz_piper,
            commands::previsualizar_reorganizacion,
            commands::aplicar_reorganizacion,
            commands::listar_trabajos,
            commands::cancelar_trabajo,
            commands::telegram_conectar,
            commands::telegram_estado,
            commands::telegram_chats_info,
            commands::telegram_autorizar_chat,
            commands::telegram_revocar_chat,
            commands::telegram_desconectar,
        ])
        .run(tauri::generate_context!())
        .expect("error ejecutando la aplicación Tauri");
}
