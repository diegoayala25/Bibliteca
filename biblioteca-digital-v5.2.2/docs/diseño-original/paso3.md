Muestra los triggers en SQLite para actualizar automáticamente la columna updated_at y cambiar el estado_lectura a TERMINADO cuando progreso_pagina sea igual a total_paginas.

Estos son los **triggers SQL** para gestionar la actualización automática de fechas de modificación (`updated_at`) y la sincronización inteligente del estado de lectura según el avance del usuario.

```sql
-- ============================================================================
-- 1. TRIGGERS DE ACTUALIZACIÓN TEMPORAL (updated_at)
-- La cláusula WHEN evita bucles infinitos de recursión en SQLite.
-- ============================================================================

CREATE TRIGGER IF NOT EXISTS trg_autores_updated_at
AFTER UPDATE ON autores
FOR EACH ROW
WHEN OLD.updated_at = NEW.updated_at
BEGIN
    UPDATE autores
    SET updated_at = CURRENT_TIMESTAMP
    WHERE id = NEW.id;
END;

CREATE TRIGGER IF NOT EXISTS trg_obras_updated_at
AFTER UPDATE ON obras
FOR EACH ROW
WHEN OLD.updated_at = NEW.updated_at
BEGIN
    UPDATE obras
    SET updated_at = CURRENT_TIMESTAMP
    WHERE id = NEW.id;
END;

CREATE TRIGGER IF NOT EXISTS trg_archivos_updated_at
AFTER UPDATE ON archivos
FOR EACH ROW
WHEN OLD.updated_at = NEW.updated_at
BEGIN
    UPDATE archivos
    SET updated_at = CURRENT_TIMESTAMP
    WHERE id = NEW.id;
END;

-- ============================================================================
-- 2. TRIGGERS DE ESTADO DE LECTURA (Basados en el avance de páginas)
-- ============================================================================

-- Marca como TERMINADO automáticamente cuando se alcanza o supera el total de páginas
CREATE TRIGGER IF NOT EXISTS trg_archivos_auto_completar
AFTER UPDATE OF progreso_pagina, total_paginas ON archivos
FOR EACH ROW
WHEN NEW.total_paginas > 0
 AND NEW.progreso_pagina >= NEW.total_paginas
 AND NEW.estado_lectura != 'TERMINADO'
BEGIN
    UPDATE archivos
    SET estado_lectura = 'TERMINADO'
    WHERE id = NEW.id;
END;

-- Cambia a LEYENDO si el usuario empieza a leer (progreso > 0) y estaba como NO_LEIDO
CREATE TRIGGER IF NOT EXISTS trg_archivos_auto_leyendo
AFTER UPDATE OF progreso_pagina ON archivos
FOR EACH ROW
WHEN NEW.total_paginas > 0
 AND NEW.progreso_pagina > 0
 AND NEW.progreso_pagina < NEW.total_paginas
 AND NEW.estado_lectura = 'NO_LEIDO'
BEGIN
    UPDATE archivos
    SET estado_lectura = 'LEYENDO'
    WHERE id = NEW.id;
END;

-- Regresa a NO_LEIDO si el progreso vuelve a 0
CREATE TRIGGER IF NOT EXISTS trg_archivos_auto_reset
AFTER UPDATE OF progreso_pagina ON archivos
FOR EACH ROW
WHEN NEW.progreso_pagina = 0
 AND NEW.estado_lectura != 'NO_LEIDO'
BEGIN
    UPDATE archivos
    SET estado_lectura = 'NO_LEIDO'
    WHERE id = NEW.id;
END;

```

---

### Detalles de funcionamiento

* **Prevención de bucles:** SQLite ejecuta los triggers de tipo `AFTER UPDATE` sobre la misma tabla donde realiza la modificación. La condición `WHEN OLD.updated_at = NEW.updated_at` previene que el trigger de tiempo se llame a sí mismo infinitamente.
* **Manejo de páginas cero:** La validación `NEW.total_paginas > 0` previene falsos positivos al importar archivos cuyo número total de páginas aún no se ha analizado o parseado.
* **Transiciones automáticas:** Si un usuario estaba leyendo un archivo y restablece la lectura a la página `0`, el estado cambiará a `'NO_LEIDO'`. Si pasa directamente de la primera a la última página, cambiará a `'TERMINADO'`.
