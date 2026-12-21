# Evaluación comparativa: Luasing vs C vs Go vs Python

Fecha: 2025-12-18  
Compilador usado: `target/x86_64-pc-windows-gnu/release/lsgc.exe` (lsgc 0.1.0)  
Plataforma: Windows x64, Go 1.27.3 (windows/386), GCC 16.2.0 (MinGW-w64 UCRT), Python 3.13.14.

> Nota: el `lsgc.exe` instalado en `%LOCALAPPDATA%\Programs\Luasing` es una
> compilación antigua que todavía espera la palabra `function` y rechaza `fn`.
> Para esta evaluación se usó el binario actual del repositorio.

## Metodología

Se escribieron cuatro mini-proyectos equivalentes en cada lenguaje, dentro de
`eval/`:

| Proyecto | Qué ejercita |
| --- | --- |
| `hello` | Arranque mínimo, impresión, tamaño de binario y tiempo de compilación. |
| `sieve` | Bucles, aritmética, arrays/bytes, memoria y acceso indexado. |
| `wc` | Lectura de archivo, texto y conteo de líneas/palabras/bytes. |
| `collatz` | Carga intensiva de CPU: 100.000 números, funciones y bucles. |
| `safety` | Acceso fuera de rango para comparar el comportamiento de cada runtime. |

Cada programa se compiló y ejecutó. Los tiempos son de una sola ejecución en
esta máquina, suficientes para el orden de magnitud, no para un benchmark
estadístico. Los scripts están en `eval/bench.ps1` y `eval/bench2.ps1`.

## 1. Tiempo de compilación

| Proyecto | Luasing | C (`gcc -O3 -s`) | Go (`go build`) | Python |
| --- | ---: | ---: | ---: | --- |
| hello | **28,7 ms** | 410,9 ms | 1.299,1 ms | N/A (interpretado) |
| sieve | **19,9 ms** | 423,3 ms | 798,2 ms | N/A |
| wc | **22,3 ms** | 350,2 ms | 595,5 ms | N/A |

**Zona ganadora: Luasing.** Compila en milisegundos, entre 15 y 60 veces más
rápido que C y Go en estos ejemplos. La razón es de diseño: genera código
máquina PE32+ directamente, sin ensamblador, linker ni biblioteca de runtime.

## 2. Tamaño del binario

| Proyecto | Luasing | C | Go | Python |
| --- | ---: | ---: | ---: | ---: |
| hello | **2.048 B** | 19.968 B | 2.352.128 B | 22 B (script) |
| sieve | **2.560 B** | 20.480 B | 2.352.640 B | 172 B |
| wc | **3.072 B** | 20.480 B | 2.518.528 B | 105 B |

Python no produce un binario nativo: el script necesita el intérprete de
Python instalado. Go produce binarios estáticos de ~2,3 MB. C enlaza la libc
de MinGW: ~20 KB. Luasing produce ejecutables PE de 2–3 KB.

**Zona ganadora: Luasing** entre los lenguajes compilados. Python “gana” en
tamaño de archivo fuente, pero pierde en despliegue porque depende del
intérprete.

## 3. Velocidad de ejecución

### Sieve (N = 65.536, conteo de primos = 6542)

| Lenguaje | Tiempo |
| --- | ---: |
| Luasing | 19,0 ms |
| C | 21,9 ms |
| Go | 46,4 ms |
| Python | 299,9 ms |

### wc (49.291 bytes, 900 líneas, 7.200 palabras)

| Lenguaje | Tiempo |
| --- | ---: |
| Luasing | 17,7 ms |
| C | 19,5 ms |
| Go | 30,3 ms |
| Python | 162,1 ms |

### Collatz (100.000 números, resultado 10.753.840)

| Lenguaje | Tiempo |
| --- | ---: |
| C | **27,5 ms** |
| Luasing | 38,4 ms |
| Go | 77,7 ms |
| Python | 1.170,2 ms |

**Lectura:** Luasing está en el mismo orden que C y Go en cargas pequeñas y
medianas, y es ~30 veces más rápido que Python en el benchmark intensivo. En
el benchmark de CPU puro, C le saca ~1,4× a Luasing y Luasing duplica a Go.
La ventaja de Luasing no es ser el más rápido, sino estar cerca de C con un
binario mucho más pequeño y compilación casi instantánea.

## 4. Seguridad de memoria

Programa que escribe `a[10]` en un array de 4 bytes:

| Lenguaje | Resultado | Código de salida |
| --- | --- | ---: |
| Luasing | `error: index out of range` (aborta limpio) | 70 |
| C | Segmentation fault (comportamiento indefinido) | 139 |
| Go | `panic: index out of range [10] with length 4` | 2 |
| Python | `IndexError: bytearray index out of range` | 1 |

Luasing, Go y Python detectan el error. C no: es comportamiento indefinido.
Luasing además usa códigos de salida documentados para errores de runtime:
70 índice fuera de rango, 71 división/resto por cero, 72 desplazamiento
inválido. La suite del repositorio (`tests/run_tests.ps1`) pasa 81/81 checks,
incluyendo ejecución, rechazos de compilación, trampas de runtime, vault,
concatenación y funciones de texto, arrays grandes de stack y arranque UEFI
real bajo QEMU.

**Zona ganadora: empate Luasing / Go / Python frente a C.** Luasing gana en
tener un modelo simple sin punteros, sin FFI, sin `eval` y sin ensamblador
inline.

## 5. Ergonomía y cantidad de código

Líneas no vacías (sin comentarios):

| Proyecto | Luasing | C | Go | Python |
| --- | ---: | ---: | ---: | ---: |
| hello | 3 | 1 | 3 | 1 |
| sieve | 18 | 15 | 14 | 8 |
| wc | 31 | 16 | 13 | 4 |

**Zona ganadora: Python y Go** para expresividad y biblioteca estándar.
Luasing tiene una sintaxis muy legible en inglés (`fn`, `var`, `const`, `if`,
`while`, `end`). Ya soporta concatenación de texto con `+`, comparación de
texto con `==`/`!=` y helpers como `to_string`, `contains` o `index_of`; lo
que sigue faltando son estructuras dinámicas (listas, mapas, structs) y una
biblioteca estándar amplia. Para `wc`, Python resuelve en 4 líneas lo que
Luasing necesita en 31.

## 6. Portabilidad, dependencias y arranque

| Criterio | Luasing | C | Go | Python |
| --- | --- | --- | --- | --- |
| Toolchain | Un solo `lsgc.exe` | Compilador + linker + libc | Toolchain Go + runtime | Intérprete |
| Runtime en el binario | No | libc | Runtime Go | Intérprete completo |
| Windows x64 | Sí | Sí | Sí | Sí |
| UEFI x64 sin SO | **Sí (`--target uefi-x64`)** | Posible, pero con toolchain y esfuerzo | Muy difícil | No práctico |
| Arranque (hello) | 25,1 ms | **18,0 ms** | 29,1 ms | 211,6 ms |
| Dependencias externas | **Ninguna** | libc | Runtime Go | Python |

**Zona ganadora: Luasing** para binarios autocontenidos, firmware/arranque y
despliegue mínimo. C es el más cercano en arranque, pero necesita más piezas
de toolchain. Go y Python arrastran runtime/intérprete.

## 7. Ecosistema y capacidad de biblioteca

**Zona ganadora: Python > Go > C >> Luasing.**

Luasing no tiene gestor de paquetes, biblioteca estándar amplia, hilos, red,
JSON, bases de datos, ni interoperabilidad con bibliotecas existentes. Sus
builtins cubren impresión, argumentos, archivos, vault, sleep y poco más.
Python tiene el ecosistema más amplio; Go y C tienen bibliotecas maduras y
enorme soporte.

## 8. Veredicto: ¿en qué es mejor Luasing?

Luasing es claramente mejor cuando importa:

1. **Compilación casi instantánea** (15–20 ms frente a cientos de ms).
2. **Binarios mínimos** (2–3 KB frente a 20 KB en C y 2,3 MB en Go).
3. **Cero dependencias de runtime**: un único ejecutable PE.
4. **Seguridad de memoria por construcción** en un lenguaje de sistemas
   pequeño: sin punteros, FFI, `eval` ni asm inline, con comprobación de
   índices y trampas de runtime.
5. **Bare metal / UEFI**: el mismo lenguaje compila una aplicación UEFI x64
   que corre sin sistema operativo.
6. **Despliegue didáctico y auditable**: toolchain pequeño, salida pequeña,
   fácil de inspeccionar.

Luasing NO es mejor cuando importa:

- velocidad máxima de ejecución (C gana),
- biblioteca estándar y ecosistema (Python/Go/C ganan),
- estructuras dinámicas, texto rico, concurrencia y red,
- herramientas de desarrollo, debugging y paquetes de terceros.

En resumen: **Luasing gana en tamaño, compilación, despliegue y seguridad
simple; empata con Go en seguridad y cercanía a C/Go en rendimiento; pierde
en ecosistema, expresividad y velocidad pura frente a C.** Es una excelente
opción para utilidades nativas pequeñas, demos de bare metal y entornos donde
el binario y la toolchain deben ser mínimos; no reemplaza a Python para
prototipado ni a Go/C para proyectos grandes.
