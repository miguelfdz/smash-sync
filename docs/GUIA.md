## Primera configuración

- En **Ajustes**, usa **Explorar** para elegir la carpeta `ultimate\mods` que contiene las carpetas de los mods.
- En **Ajustes**, elige una carpeta de respaldos en la PC, fuera del origen y de la tarjeta. Es opcional y se utiliza cuando eliges una copia externa completa.
- **Guardar ajustes** conserva las rutas, la letra y la etiqueta de la tarjeta para tu usuario de Windows. También se guardan al analizar. El archivo está en `%LOCALAPPDATA%\SmashSync\settings.txt` y no se distribuye con el ejecutable.

## Comparar sin escribir en el Switch

1. Si vas a editar la biblioteca, usa **Abrir MOSAIC**. En **Ajustes** elige el ejecutable de MOSAIC instalado en tu PC. Termina las actualizaciones y cierra MOSAIC y el juego.
2. Conecta la tarjeta o inicia el servidor MTP por USB. Pulsa **Detectar** si conectaste el dispositivo después de abrir la aplicación. Para tarjeta directa introduce su letra y etiqueta de volumen. Al pulsar **Switch por MTP**, la aplicación busca la consola de nuevo. Comprueba que el destino sea la microSD. Si falta la carpeta, **Crear ultimate/mods** crea solo los directorios necesarios. La detección por sí sola no escribe en la tarjeta.
3. En MTP, pulsa **Verificar todo** la primera vez. Compara la estructura y las huellas SHA-256 del Switch con la PC. Guarda una referencia local en `%LOCALAPPDATA%\SmashSync` para ese dispositivo y carpeta de origen. Al migrar una pareja ya cotejada con una versión anterior, **Ajustes** también permite importar las huellas de la PC si ya confirmaste que las bibliotecas son idénticas. Esa importación comprueba solo los nombres de los mods de la tarjeta.
4. Después, usa **Análisis rápido**. Compara las huellas de la PC con la referencia y consulta la lista de mods del Switch. Solo descarga para comparar los mods con cambios locales, los que se retirarán y los desconocidos. Si editaste la tarjeta por otro medio, cambiaste de tarjeta o necesitas certificar la igualdad de cada archivo, vuelve a **Verificar todo**. Una edición dentro de una carpeta sin cambios locales puede pasar inadvertida en modo rápido. Para tarjeta directa usa **Analizar cambios**.
5. El **Registro de actividad** muestra la hora de cada evento. La barra mide el avance por cantidad de mods. Un mod grande puede tardar más que varios pequeños juntos. Puedes desplazarte por el registro y usar **Copiar** o **Guardar registro…** antes de iniciar otra operación. Revisa los nombres y las rutas personales antes de compartirlo.
6. El resumen indica qué se agregaría, actualizaría o retiraría del Switch para igualarlo a la PC. Si solo quieres comparar, termina aquí.

## Aplicar un plan revisado

En **Plan listo**, pulsa **Transferir a la Switch** o **Transferir a la microSD**. Elige si deseas una copia completa en la PC y pulsa **Confirmar transferencia** para empezar. Con respaldo se descarga toda la biblioteca activa una vez y se verifica en la PC. Sin respaldo se apartan las carpetas sustituidas o retiradas en la propia tarjeta. Esto permite revertir movimientos si el servidor sigue disponible, pero no protege ante daños o pérdida de la tarjeta. La aplicación conserva el plan y comprueba fechas y tamaños locales antes de aplicarlo. El modo incremental MTP verifica las carpetas afectadas y la lista de mods, sin releer todo el contenido del Switch. Mantén el juego y MOSAIC cerrados.

## Tarjeta y MTP

- **Tarjeta directa**. Solo se preparan los mods nuevos y modificados. Los anteriores se conservan en `backup\MOSAIC-…\mods-anteriores`.
- **MTP experimental**. Requiere que Windows vea un dispositivo portátil compatible, con una sola microSD de destino identificable. Se filtran los nombres de dispositivo y almacenamiento. Un servidor con un nombre distinto podría no detectarse. Activa únicamente la microSD. Se necesita lectura, espacio libre consultable, creación, subida y cambio de nombre de carpetas. Si falla alguna operación, revisa el registro y usa la conexión directa.
- Las sincronizaciones nuevas usan una carpeta temporal en ultimate y envían solo los mods nuevos o modificados, completos por mod. Los retirados y las versiones sustituidas se apartan en ultimate/MOSAIC-…-anterior. Se requieren 64 MiB de margen además del tamaño de las carpetas a enviar. La copia externa completa y la verificación completa son opcionales. El servidor debe poder mover carpetas por WPD y se comprueba con una carpeta vacía antes del envío. Si no lo permite, utiliza la tarjeta directa.
- Las cargas completas iniciadas en versiones anteriores se pueden reanudar. La aplicación coteja el contenido de la preparación y solo sube elementos ausentes. Si ya se verificó toda la preparación, pasa a comprobar la biblioteca activa sin volver a subir archivos.
- **Detalles MTP** muestra las rutas repetidas, sus identificadores y los hashes. La vista normal resume las coincidencias. Verde indica una comprobación correcta, ámbar señala cambios o acciones pendientes y rojo indica un error. La aplicación agrupa identificadores repetidos para la misma ruta. Si los identificadores difieren, comprueba el contenido de ambos archivos o árboles antes de contarlos una sola vez. No borra duplicados basándose en el nombre. Si hay diferencias, detén el servidor una vez que termine la operación y vuelve a iniciarlo para refrescar la lista.

## Reanudar una carga MTP

1. Espera a que la app indique que se detuvo. Si Windows sigue mostrando el dispositivo pero no abre archivos, cierra y vuelve a iniciar el servidor MTP en la consola.
2. En **Sincronizar** pulsa **Switch por MTP**. Conserva las mismas carpetas de origen y respaldo.
3. **Recuperar plan** compara el origen con el respaldo o el inventario local vinculado a una única preparación pendiente en la tarjeta. El inventario solo contiene rutas, tamaños y huellas. No permite restaurar archivos. No edites las bibliotecas durante la recuperación.
4. Al pulsar **Reanudar transferencia** y **Confirmar y reanudar**, la app coteja por SHA-256 los elementos temporales y omite los verificados. Si encuentra un archivo incompleto o ajeno al plan, se detiene. Conserva la carpeta temporal en ultimate, cuyo nombre abreviado empieza por d (incremental) o s (anterior) y lleva cuatro dígitos hexadecimales.
5. La app coteja las carpetas afectadas con el plan y la carpeta preparada contra el origen antes de intercambiarlas. Si tras el intercambio aparece **Verificación pendiente**, reinicia el servidor MTP y pulsa **Análisis rápido** para revisar los cambios o **Verificar todo** para cotejar cada archivo. Comprueba que indique **Sin cambios** antes de jugar.


## Activación de mods nuevos
En la confirmación, **Activar los mods nuevos en ARCropolis** viene marcado. Cierra Smash antes de aplicar. Tras verificar los archivos, Smash Sync añade al perfil activo solo las carpetas nuevas respecto del destino. Un cambio de nombre cuenta como carpeta nueva. Los mods ya instalados conservan su estado. En la CLI se solicita con `--apply --enable-new`.

Requiere una sola cuenta reconocible en `ultimate/arcropolis/config` y un perfil compatible (4.0.2–4.1.4). En SD y MTP se verifica una copia temporal y se conserva el perfil anterior como `SmashSync-*.bak` junto al original. Si se interrumpe el reemplazo, revisa el registro y recupera el archivo del perfil desde ese respaldo antes de abrir Smash. Si se omite la activación, usa el gestor de ARCropolis. La verificación por SHA-256 de los mods comprueba archivos, no su estado en el juego.
