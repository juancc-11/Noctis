# Noctis — Guía Maestra para Claude Code

## 1. Propósito y Stack Tecnológico
- **Aplicación:** **Noctis**, herramienta de diagnóstico, monitoreo y administración remota en LAN para Windows y Linux, sin dependencia de internet durante la evaluación.
- **Stack:**
  - Frontend: **React + TypeScript + Tauri v2** (`invoke` y `listen` tipados).
  - Backend: **Rust (`src-tauri`)** con ejecución asíncrona, control de *timeouts*, cancelación y manejo explícito de errores.
- **Compatibilidad:**
  - Cliente ejecutable tanto en **Windows** como en **Linux**[cite: 5, 18].
  - Destinos administrados: `BOSGAME` (Windows) y `raspi01`, `raspi02`, `raspi03` (Raspberry Pi 5 con Linux).

## 2. Paleta Oficial y Estilo Visual (*Luminous Glassmorphism*)
- **Colores oficiales (usar exclusivamente estos 6):**
  - **Midnight Blue:** `#1F1B71`
  - **Daisy Bush:** `#4E30A1`
  - **Mystic Blue:** `#5946B2`
  - **Chalky:** `#ECD595`
  - **Dark Goldenrod:** `#B8870B`
  - **Deep Buttered Rum:** `#A5730C`
- **Texto principal:** `#FAF8F5` (garantizando alto contraste sobre superficies oscuras y translúcidas).
- **Identidad y estética:**
  - Logo basado en el escarabajo rinoceronte dorado trepando/volando junto a la luna creciente y estrellas, con animación de carga (incluyendo variante en barra horizontal) y estética *Luminous Glassmorphism*.
  - Tarjetas y paneles con *backdrop blur* moderado, bordes finos en `Mystic Blue` (`#5946B2`) y acentos/destellos en `Chalky` (`#ECD595`), `Dark Goldenrod` (`#B8870B`) y `Deep Buttered Rum` (`#A5730C`), sin saturar tablas ni bloques largos de lectura.

## 3. Estructura de Pantalla y Navegación Obligatoria
- **Barra de contexto superior fija:** Debe mostrar siempre la identidad del estudiante, el equipo seleccionado, su IP y el estado de conexión antes de ejecutar cualquier operación[cite: 10, 17].
- **Las 8 secciones del menú:**
  1. `Panel principal` (equipos, recursos y alertas)
  2. `Equipos y conexiones` (inventario, autenticación, estudiante y carpeta)
  3. `Monitoreo` (CPU, RAM, discos y procesos)
  4. `Red y diagnóstico` (interfaces, conectividad y puertos)
  5. `Administración remota` (servicios y menú de 5 instrucciones de `raspi03`)
  6. `Archivos y recuperación` (exploración, transferencias, respaldo, restauración y ruta revelada de `BOSGAME`)
  7. `Mantenimiento` (análisis y limpieza de `Temporales`)
  8. `Historial e informes` (evidencias, errores e informe individual)

## 4. Reglas de Arquitectura, Datos y Seguridad
- **Contrato de operación:** Cada operación backend debe devolver `destino`, `estado`, `resultado`, `error` y `tiempo` (duración).
- **Concurrencia y UX:** Nunca bloquear la UI durante consultas o transferencias; permitir configurar intervalos y *timeouts* y cancelar operaciones en curso. Prohibido usar métricas simuladas o botones sin funcionalidad real.
- **Estados visibles:** Combinar siempre **texto y color** en los indicadores de estado (distinguiendo inventario, disponibilidad de red y sesión autenticada; y en red/puertos, distinguiendo conexión aceptada, rechazada y sin respuesta sin asumir que un equipo sin `ping` está apagado).
- **Credenciales y secretos:** Nunca guardar contraseñas en texto plano, en el inventario persistente, en registros ni en el código fuente[cite: 10, 16, 18]. Mantener credenciales sensibles únicamente en memoria durante la sesión.
- **Rutas, carpetas e integridad:**
  - Respetar separadores y reglas de rutas de Windows (`C:\Laboratorio\<ID>`) y Linux (`/srv/laboratorio/<ID>`), además de la carpeta local y `<ID>` en `Recuperados`.
  - Crear/conservar `Archivos`, `Respaldos`, `Evidencias`, `Informes` y `Temporales`, junto con `identificacion.txt` y `actividad.csv`, separando sesiones.
  - Validar rutas para impedir *path traversal* (`..`, enlaces/rutas fuera del espacio asignado), salvo la excepción controlada de la ruta revelada en `BOSGAME` para la acción de recuperación.
  - Medir transferencias reales (archivo, destino, tamaño/bytes, porcentaje sin dividir entre cero en archivos vacíos, velocidad actual y promedio en `MB/s` o `MiB/s`, tiempo transcurrido, ETA y estados) y verificar integridad comparando sumas de comprobación antes de dar por completada una transferencia, copia o restauración.
- **Evidencias y cola pendiente:** Registrar operaciones (incluyendo fallos y diferenciando ejecución de verificación) sin secretos; si falla el registro o informe remoto, conservarlo como pendiente local y sincronizarlo después sin duplicar.
- **Menú de `raspi03` (5 instrucciones):** Mostrar la instrucción real antes de ejecutarla y su salida después, usar plantillas controladas y argumentos validados (nunca concatenar entrada libre), proteger el puerto administrativo y exigir comprobación real (no solo código de salida ni espera agotada) antes de marcar el laboratorio listo.