# Decisiones tecnicas

Cada decision sigue el mismo formato: **decision**, **alternativas
consideradas**, **por que esta**. Se documentan solo las que tienen un
contraargumento real; las obviedades no aportan.

---

## 1. El dinero es un entero escalado (`i64` de centavos), no un decimal de proposito general

**Decision.** `Money` es una tupla-struct sobre `i64` cuyo valor son centavos de
peso colombiano. La escala es fija en 2 y no es configurable. `rust_decimal`
sigue en el arbol de dependencias, pero solo para cantidades (`Quantity`, hasta 6
decimales) y tarifas (`TaxRate`), nunca para almacenar un importe.

Multiplicar dinero por una cantidad o por una tarifa si pasa por `Decimal`, que
es exacto en base 10: es el unico camino en el que un importe y un valor de otra
escala se encuentran. El resultado vuelve a `i64` en el mismo paso, redondeando
half-up, de modo que ningun `Decimal` sobrevive al final de la operacion y la
escala de salida nunca depende del valor.

**Alternativas consideradas.**

- `f64`. Descartado sin discusion: `0.1 + 0.2 != 0.3`. En una factura de 200
  lineas el error acumulado se vuelve visible en pesos y la DIAN rechaza el
  documento.
- `rust_decimal::Decimal` como tipo del importe. Es exacto y su rango (96 bits de
  mantisa) es enorme. Pero su escala es *dinamica*: `Decimal::from_str("10")` y
  `Decimal::from_str("10.00")` son iguales bajo `==` pero se imprimen distinto.
  El CUFE es un hash sobre una cadena, asi que un `10` donde deberia ir `10.00`
  produce un documento invalido con un mensaje inutil. Blindarse contra eso
  significa normalizar la escala en cada punto de salida y confiar en que nadie
  se olvide.
- `bigdecimal` / entero de precision arbitraria. Rango ilimitado a cambio de
  asignaciones en heap en cada operacion y de no poder ser `Copy`.

**Por que esta.** Con `i64` de centavos, la escala es una propiedad del *tipo* y
no del valor: `Display` no puede producir otra cosa que dos decimales, porque no
hay ningun estado que decida algo distinto. Eso convierte el requisito de formato
del CUFE en algo que el compilador sostiene solo. Ademas `Money` queda `Copy`,
`Ord`, `Hash` y `Eq` sin trampas, lo que hace que las propiedades de `proptest`
(asociatividad, conmutatividad, elemento neutro) se puedan afirmar directamente.

El rango es +-92 233 720 368 547 758.07 COP, unas cinco ordenes de magnitud por
encima del PIB colombiano. La aritmetica que puede desbordar expone variantes
`checked_*`; `Add` y `Sub` entran en panico, igual que los enteros de Rust en
modo debug. El desbordamiento se reporta como `E-TOTAL-006`, no se envuelve en
silencio.

Refuerzo mecanico: `Cargo.toml` activa `clippy::float_arithmetic = "deny"`. No
es que "por convencion no usamos floats": es que el crate no compila con
`-D warnings` si alguien lo intenta.

---

## 2. Se redondea por linea y los totales son sumas exactas, en vez de calcular el impuesto sobre la base agrupada

**Decision.** Hay exactamente dos redondeos por linea:
`gross = round_half_up(precio * cantidad)` y
`tax = round_half_up((gross - descuento) * tarifa / 100)`.
Todo lo demas es suma exacta. El `TaxAmount` de un `TaxSubtotal` es la suma de
los impuestos de sus lineas, **no** `round(base_agrupada * tarifa)`.

**Alternativas consideradas.**

- Agrupar primero y aplicar la tarifa una sola vez por grupo. Tiene una ventaja
  concreta: garantiza que `TaxSubtotal/TaxAmount == round(TaxableAmount *
  tarifa)` de forma exacta, que es justamente lo que valida la DIAN a nivel de
  subtotal.
- Guardar mas decimales internamente y redondear solo al serializar. Difiere el
  problema: el CUFE se calcula sobre los valores ya formateados, asi que el
  redondeo tiene que ocurrir antes de todos modos.

**Por que esta.** La linea es el hecho economico atomico. Si el impuesto de la
linea se deriva del grupo, la factura deja de reconciliar linea por linea: una
nota credito parcial sobre una sola linea no puede reversar un importe que nunca
existio como tal, y cualquier conciliacion contra el ERP del cliente empieza a
producir diferencias que nadie sabe explicar.

El costo de la decision esta acotado y es medible: la diferencia entre la suma de
impuestos de linea y el impuesto recalculado sobre la base del grupo es como
maximo `0.005 * n` pesos, con `n` = numero de lineas del grupo. Con 200 lineas
eso es un peso. Por eso la regla `E-TOTAL-004` — que solo aplica al validar
documentos ajenos — usa una tolerancia de COP 1.00, la misma que admite la DIAN.
Las demas comprobaciones de totales (`E-TOTAL-001/002/003/005`) son sumas puras y
se exigen **exactas, con tolerancia cero**.

`half-up` (medio alejandose de cero) y no `half-even`: es la convencion contable
colombiana y la que espera la DIAN. `half-even` sesga menos en agregados grandes,
pero aqui la compatibilidad con el validador oficial manda sobre la elegancia
estadistica.

---

## 3. `ValidInvoice` es la unica puerta al serializador

**Decision.** `Invoice` es dato plano con campos publicos: cualquiera lo arma y
lo modifica. `ValidInvoice::new(invoice, &key)` valida, agrega totales y calcula
el CUFE de una vez, y devuelve `Result<ValidInvoice, ValidationReport>`.
`xml::write_invoice` acepta **solo** `&ValidInvoice`.

**Alternativas consideradas.**

- Un unico tipo `Invoice` con un metodo `validate()` que devuelve un informe, y
  un `write_invoice(&Invoice)` que lo llama por dentro. Mas simple, pero permite
  serializar sin validar y obliga a revalidar en cada llamada.
- Un builder que valide campo a campo y falle en el primer error. Choca de frente
  con el requisito de devolver *todos* los errores.
- Hacer privados los campos de `Invoice` y exponer solo constructores validados.
  Encapsula mejor, pero vuelve tediosa la construccion en tests y fuerza a
  duplicar cada campo en un tipo "draft".

**Por que esta.** Es "parse, don't validate" aplicado en el unico punto donde
paga: la frontera de salida. `ValidInvoice` no es un `Invoice` con una bandera —
es un tipo que no se puede construir sin haber pasado la validacion, y que
ademas *carga la evidencia*: los `Totals` y el `Cufe` ya calculados. Eso elimina
dos clases de bug de un golpe: serializar algo invalido, y que el CUFE del
`cbc:UUID` se calcule con unos totales distintos de los que terminan en
`cac:LegalMonetaryTotal`, porque son literalmente los mismos valores.

`Invoice` se mantiene con campos publicos a proposito: la validacion tiene que
poder ver una factura rota para poder describirla. Un modelo que solo permite
representar facturas correctas no podria implementar el validador.

---

## 4. Los newtypes de importe son guardas de *formato*; las reglas de negocio viven en el validador

**Decision.** `Money::parse` rechaza mas de 2 decimales; `Quantity::parse`
rechaza mas de 6; `TaxRate::parse` rechaza mas de 3. Y nada mas. Una cantidad de
`0`, un precio de `-100.00` y una tarifa de `7` **parsean sin problema**. Que la
cantidad deba ser positiva (`E-LINE-002`), el precio no negativo (`E-LINE-003`) y
la tarifa una de {0, 5, 19} (`E-LINE-007`) son reglas del validador.

**Alternativas consideradas.**

- Hacer los invariantes parte del tipo: `Quantity` estrictamente positiva,
  `TaxRate` en `[0, 100]`. Es lo que uno escribe por reflejo en Rust, y hace
  imposible representar estados invalidos.

**Por que esta.** El requisito central de este proyecto es que el validador
devuelva **todos** los errores a la vez. Si `Quantity` fuera positiva por
construccion, un JSON con `"quantity": "0"` fallaria en `serde`, en el primer
campo malo, y el usuario recibiria un unico error de deserializacion en vez de
la lista completa de once problemas que tiene el documento. El invariante en el
tipo *destruye* la funcionalidad principal.

Peor aun: al validar un XML producido por otro sistema, el archivo *va a*
contener valores fuera de rango — es precisamente lo que hay que detectar y
reportar. Un tipo que no puede representarlos no puede describirlos.

La linea divisoria queda entonces asi: el tipo garantiza lo que es *invariante
de representacion* (la escala, que hace que `Display` sea determinista y que el
CUFE sea reproducible); el validador se encarga de lo que es *regla de negocio*
(rangos, catalogos, coherencia entre campos). Esa frontera es explicita y esta
documentada en el rustdoc de cada tipo, no es un accidente.

El precio a pagar es que `Money`, `Quantity` y `TaxRate` no son "correctos por
construccion" y hay que acordarse de validar. Se mitiga con la decision 3:
`ValidInvoice` no se puede construir sin pasar por el validador.

---

## 5. El XML se escribe a mano con `quick-xml`, no con `serde` derive

**Decision.** El serializador emite eventos de `quick-xml` explicitamente, en el
orden que dicta el esquema UBL 2.1. No hay `#[derive(Serialize)]` sobre los
tipos del dominio para producir XML.

**Alternativas consideradas.**

- `quick-xml::se` con `serde`. Menos codigo y menos aburrido. Pero el orden de
  los elementos queda atado al orden de los campos del struct, los namespaces con
  prefijo (`cac:`, `cbc:`) y los atributos (`currencyID`, `schemeID`,
  `unitCode`) se expresan con `@` y `$text` de forma incomoda, y aparecen tipos
  intermedios que existen solo para complacer al derive.
- Plantillas de texto (`askama`, `format!`). Da control total del byte, pero el
  escapado de XML pasa a ser responsabilidad de quien escribe la plantilla; un
  `&` en la razon social de un cliente rompe el documento.
- `xml-rs` / `libxml2`. Mas pesadas y, en el caso de `libxml2`, una dependencia
  nativa que rompe la promesa de "clonar y compilar".

**Por que esta.** UBL 2.1 define secuencias `xs:sequence`: el orden de los
elementos es parte del esquema, no una preferencia estetica. Un documento con
`cbc:IssueTime` antes de `cbc:IssueDate` no valida. Escribir el orden a mano lo
hace explicito y revisable en el diff; con derive queda escondido en el orden de
declaracion de un struct, donde un `cargo fmt` o un refactor bienintencionado lo
puede alterar sin que nada avise.

Ademas el requisito de golden files exige salida deterministica **byte a byte**:
indentacion de 2 espacios, `\n`, un elemento por linea, un unico `\n` final,
namespaces declarados en la raiz en orden fijo. Eso es una decision de formato de
salida, y el serializador de `serde` no la expone. `quick-xml` sigue haciendo el
escapado correcto del texto, que es la parte que no conviene escribir a mano.

---

## 6. La clave tecnica es un tipo opaco leido del entorno, nunca un argumento de CLI

**Decision.** `TechnicalKey` envuelve un `String` con el campo privado. Su
implementacion de `Debug` y de `Display` imprime `TechnicalKey(<redacted>)`. Solo
`expose()` — nombre deliberadamente incomodo — devuelve el contenido. Se obtiene
de la variable de entorno `DIAN_TECHNICAL_KEY` o de un archivo con
`--technical-key-file`. **No existe** una opcion `--technical-key <VALOR>`.

**Alternativas consideradas.**

- Pasarla como `String` y ya. Es lo mas comodo y lo que hace casi todo el codigo
  de ejemplo que circula sobre facturacion DIAN.
- Aceptar `--technical-key <VALOR>` en la CLI. Es lo mas descubrible.
- Usar `secrecy::Secret<String>`. Aporta exactamente esta semantica ya empaquetada
  y con `zeroize`.

**Por que esta.** Un `String` desnudo termina en un `dbg!`, en un
`#[derive(Debug)]` de la estructura que lo contiene, o en un `tracing::info!` de
la factura completa. El tipo opaco hace que la fuga tenga que ser deliberada:
`Debug` no puede imprimirlo, asi que ninguna estructura que lo contenga lo filtra
por accidente al derivar `Debug`.

Lo de la CLI no es paranoia teorica: un argumento de linea de comandos queda en
`~/.bash_history`, es visible para cualquier usuario de la maquina via `ps aux`, y
se registra en los logs de CI. La variable de entorno tampoco es perfecta, pero
no queda en el historial y no la ve `ps` de otro usuario en Linux. El archivo es
la opcion buena cuando hay un gestor de secretos que monta un fichero.

No se uso `secrecy` porque para un solo secreto, en un binario que no es de larga
duracion, el borrado de memoria (`zeroize`) no compra gran cosa frente a una
dependencia mas; lo que si compra es la redaccion en `Debug`, y eso son quince
lineas. Si aparecieran mas secretos, la decision se revisa.

La bandera `--explain-cufe` **si** imprime la clave, porque imprime la cadena
completa que se hashea. Es una herramienta de depuracion, esta fuera del camino
por defecto, y su texto de ayuda lo dice.

---

## 7. Las rutas de error se expresan en terminos de UBL, aunque la entrada sea JSON

**Decision.** `ValidationError::path` siempre usa nombres de elementos UBL con
indices base 1: `/Invoice/InvoiceLine[2]/Price/PriceAmount`. Da igual si el
documento entro como JSON por `build` o como XML por `validate`. Los errores del
informe salen ordenados por `(path, code)`.

**Alternativas consideradas.**

- Rutas en terminos de la fuente: JSON Pointer (`/lines/1/unit_price`) cuando la
  entrada es JSON, XPath cuando es XML. Es lo mas util para quien esta editando
  ese archivo concreto.
- Un `enum` de ruta tipado en vez de un `String`. Mas seguro, imposible de
  desincronizar, pero infla el API publico con un tipo que la gente solo quiere
  imprimir.
- Devolver el indice de linea y el nombre del campo por separado, sin ruta.

**Por que esta.** Una regla de validacion tiene *una* identidad. Si `E-LINE-003`
apuntara a `/lines/0/unit_price` cuando viene de JSON y a
`/Invoice/InvoiceLine[1]/Price/PriceAmount` cuando viene de XML, cada test
tendria que duplicarse por origen, y quien reporta un bug tendria que aclarar por
donde entro el documento. Con una sola ruta canonica, el codigo y la ruta
identifican la regla y nada mas.

Se eligio UBL como vocabulario canonico y no JSON porque el XML es el documento
legal: es lo que se le envia a la DIAN, lo que un revisor fiscal abre, y el
vocabulario en el que estan escritas las reglas oficiales (`FAU`, `FAS`, ...).
El JSON de entrada es un detalle de esta herramienta; el UBL no. Como el esquema
JSON refleja el modelo de dominio uno a uno, la traduccion mental es directa:
`lines[0]` es `InvoiceLine[1]`.

Los indices son base 1 por consistencia con XPath y con `cbc:ID` de la linea,
que en UBL tambien empieza en 1. Es una trampa clasica y por eso queda dicho
aqui y en el README.

El ordenamiento por `(path, code)` no es cosmetico: sin el, el informe dependeria
del orden en que corrieron las reglas, y un golden del informe seria fragil ante
cualquier reordenamiento del validador.

## 8. La nota credito comparte el lector con la factura, parametrizado por tipo

`Invoice` y `CreditNote` comparten las partes, los totales, los impuestos y la
mayoria de las reglas. Difieren en cuatro cosas: el elemento raiz, el nombre del
elemento de linea (`InvoiceLine` / `CreditNoteLine`), el de la cantidad
(`InvoicedQuantity` / `CreditedQuantity`) y el codigo unico (CUFE / CUDE).

La alternativa era un segundo lector. Se descarto porque duplicaba ~700 lineas
que se irian separando con el tiempo: el dia que se corrija un bug de lectura de
importes habria que acordarse de corregirlo dos veces.

Lo que se hizo: un `DocumentKind` del que salen los nombres de elemento y el
prefijo de las rutas reportadas, y un lector que lo lleva como campo. Que el
camino de la factura no cambio se demuestra sin argumentar: los 234 tests que
existian antes del cambio pasan sin haber editado ninguno.

`read_invoice` sigue rechazando una nota credito con el mismo mensaje de siempre.
Quien pidio explicitamente una factura debe seguir recibiendo el mismo rechazo;
el que acepta los dos documentos es `read_document`, que es nuevo.

## 9. El CUDE se construye con el PIN del software, y por eso el PIN es su propio tipo

El CUDE de una nota credito se calcula igual que el CUFE de una factura, con los
mismos campos en el mismo orden, salvo uno: donde el CUFE lleva la **clave
tecnica**, el CUDE lleva el **PIN del software registrado**.

Son dos secretos distintos, y confundirlos no produce un error visible: produce
un digest perfectamente bien formado —96 caracteres hexadecimales— que
simplemente esta mal. Ningun chequeo de forma lo detecta. Por eso `SoftwarePin`
es un tipo aparte de `TechnicalKey` en vez de un `String`: el compilador impide
pasar uno donde va el otro.

Por la misma razon `validate_xml_with` recibe los dos por separado y cada
documento solo recibe el suyo, y `GET /salud` publica `verificaCufe` y
`verificaCude` como dos banderas y no como una: un despliegue puede tener la
clave y no el PIN, y colapsarlas haria creer que verifica notas credito cuando
no puede.

### Sobre la confianza en la formula

**ALTA, pero no verificada contra la fuente primaria.** Se triangulo en dos
implementaciones independientes en produccion (`bit4bit/facho` en Python y
`OCA/l10n-colombia` para Odoo, esta ultima con un test llamado
`test_cude_uses_pin_instead_of_technical_key`), y ademas se recalculo el SHA-384
a mano contra vectores de prueba, coincidiendo byte a byte. Una tercera
implementacion que usa la clave tecnica para notas credito se descarto por
contradecir a las otras dos; su propio autor dejo un comentario `OJO CUDE`.

El Anexo Tecnico oficial de la DIAN, seccion 11.1, es un PDF de mas de 700
paginas del que no se pudo leer el cuerpo. **Mientras eso no se confirme, la
formula se trata como no verificada**, igual que cualquier otra cifra normativa
de este ecosistema.

Lo que **no** se implemento por no poder confirmarlo: los valores exactos de
`cbc:CustomizationID` y `cbc:ProfileID` para una nota credito bajo el Anexo 1.9.
No hay regla que los valide. Inventarlos por analogia con la factura habria sido
peor que no tenerlos.

## 10. La CLI y el servicio HTTP tienen que dar la misma respuesta sobre el mismo documento

Cuando se agrego el soporte de nota credito, `validate` no aprendio a leer el PIN
del software. El resultado fue una divergencia entre las dos puertas de entrada a
la misma libreria: sobre una nota credito con el CUDE equivocado, el servicio HTTP
reportaba `E-CUFE-001` y la CLI decia `{"valid":true}`. Con 96 ceros como CUDE, la
CLI seguia diciendo que si.

No es un detalle de comodidad. Una libreria con dos frentes que se contradicen no
tiene un contrato, tiene dos, y el que consulte primero decide que cree.

**Decision:** `validate` lee `DIAN_SOFTWARE_PIN` del entorno exactamente como ya
leia `DIAN_TECHNICAL_KEY`, y acepta `--software-pin-file` igual que
`--technical-key-file`. Ninguno de los dos secretos se pasa por la linea de
comandos, por la razon de la decision 6.

**Cambio de comportamiento observable, y hay que decirlo:** una nota credito cuyo
CUDE no corresponde a su contenido **ahora falla** `validate` donde antes pasaba,
siempre que el PIN este disponible. Ninguna factura cambia de resultado, y sin PIN
el comportamiento es el de antes: el CUDE solo se revisa de forma.

Ademas se agrego `dian-ubl code --input <archivo>`, que imprime el codigo que un
documento *deberia* llevar. Existe porque construir un documento de prueba no
deberia obligar a leerlo de un mensaje de error: `validate` dice que el codigo esta
mal, `code` dice cual es el correcto.

## 11. `POST /validar-factura` NO devuelve el documento parseado

**La pregunta.** El revisor, cuando el servicio confirma que un documento es
valido, lo vuelve a parsear con su propio lector para sacar siete campos de
negocio. El documento se lee dos veces, una en cada proyecto. Si la respuesta
trajera el documento parseado, el revisor podria borrar casi todo su lector.

**La decision: no.** La respuesta sigue siendo `{esValido, errores, cufe}`.

Tres razones, en orden de peso:

1. **Acopla el contrato HTTP a la forma interna del modelo.** Hoy `Invoice`,
   `InvoiceLine` y `Party` se pueden refactorizar libremente porque nadie fuera de
   este crate los ve. Publicarlos convierte cada cambio de dominio en un cambio de
   API con dos consumidores que versionar.
2. **El revisor necesita su lector de todos modos.** El caso interesante para el es
   justamente el documento que este servicio *rechaza*: para reportar "el documento
   X del lote esta mal" tiene que poder decir cual es X, y eso exige leerlo aunque
   la validacion haya fallado. Devolver el parseado solo cuando `esValido` es
   `true` no le quita esa necesidad, solo se la duplica.
3. **Los dos lectores no leen lo mismo.** Este lee lo que la validacion necesita:
   importes declarados contra recalculados, subtotales, la forma del codigo. El
   revisor lee campos de negocio: identificador, fechas, NIT de las partes, total,
   referencia a la factura. Que ambos abran el mismo XML no los hace el mismo
   lector.

La duplicacion real son unos siete campos. El acoplamiento seria permanente.

**Lo que si se hizo** para bajar el costo de esa duplicacion: `GET /salud` publica
`documentos`, para que el revisor descubra que tipos se aceptan en vez de
cablearlos.
