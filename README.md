# dian-ubl

**English summary.** `dian-ubl` is a Rust library and CLI that builds and validates
Colombian electronic invoices in the UBL 2.1 profile required by DIAN (the national
tax authority). It offers a typed domain model, exact integer-scaled monetary
arithmetic (no floating point anywhere near money), the DIAN NIT check-digit
algorithm, CUFE computation via SHA-384, deterministic UBL 2.1 serialisation, and a
validator that reports **every** problem it finds — each one anchored to a field
path — instead of stopping at the first. XAdES signing, DIAN web-service submission
and numbering-range resolution are explicitly out of scope for v1.

---

## Estado actual

La v1 esta **implementada y en verde**. Lo que hay hoy:

| Cosa | Estado |
| --- | --- |
| Contrato publico (tipos, firmas, codigos de error, formato XML) | Definido y congelado en este README |
| Aritmetica monetaria, NIT, CUFE, validador, lector y escritor UBL, CLI | Implementados |
| Fixtures de entrada y golden normativo | En `tests/fixtures/` y `tests/golden/` |
| Suite de tests (237 tests, escrita contra el contrato antes que el codigo) | 234 pasan, 3 son sondas `#[ignore]` que otros tests re-ejecutan como subproceso |
| `cargo fmt --check`, `cargo clippy -D warnings`, `cargo doc` | Verde, cero warnings |

El alcance sigue siendo el de la seccion **Fuera de alcance**: sin firma XAdES,
sin extensiones DIAN y sin envio a los servicios web. Lo que produce esta
herramienta es un UBL 2.1 estructuralmente correcto y con el CUFE bien
calculado, no un documento firmado.

---

## Que problema resuelve y por que importa

En Colombia la factura electronica es obligatoria para practicamente todo
contribuyente. El documento legal no es el PDF: es un XML UBL 2.1 con un perfil
propio de la DIAN. Emitirlo mal tiene consecuencias caras y aburridas —
rechazos del servicio de validacion previa, notas credito de correccion, y
diferencias de centavos que un revisor fiscal termina cuadrando a mano.

Tres cosas se rompen una y otra vez en las implementaciones caseras:

1. **El dinero se representa con `float`.** `0.1 + 0.2 != 0.3` en binario. En una
   factura con 200 lineas eso se convierte en un peso de diferencia entre
   `TaxInclusiveAmount` y la suma de las lineas, y la DIAN la rechaza. Aqui el
   dinero es un entero escalado, punto.
2. **El CUFE se calcula "casi bien".** Es un SHA-384 sobre una concatenacion de
   campos con un formato textual exacto. Un `10000.0` en vez de `10000.00`
   produce un hash distinto y una factura invalida, sin ningun mensaje util.
3. **La validacion aborta en el primer error.** Quien integra recibe un error,
   lo corrige, vuelve a enviar, recibe el siguiente. Aqui el validador
   devuelve la lista completa, con la ruta del campo de cada problema.

`dian-ubl` ataca esos tres puntos y deja fuera, de forma explicita, todo lo que
depende de credenciales o de la red.

---

## Arranque rapido

Requiere Rust >= 1.95 (el MSRV va declarado en `Cargo.toml`; `cargo` lo
verifica solo). No hay nada mas que instalar a mano.

```bash
git clone <url-del-repo> dian-ubl
cd dian-ubl

# compilar y correr toda la suite por defecto (sin Docker, sin red)
make check          # equivale a: cargo fmt --check && cargo clippy -D warnings && cargo test

# construir una factura de ejemplo
export DIAN_TECHNICAL_KEY='TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY'
cargo run --quiet -- build --input tests/fixtures/minimal.json --output /tmp/factura.xml

# validar el XML resultante
cargo run --quiet -- validate --input /tmp/factura.xml
```

`DIAN_TECHNICAL_KEY` es la *clave tecnica* que la DIAN entrega junto con la
resolucion de numeracion. Es un secreto: no se pasa como argumento de linea de
comandos (quedaria en el historial del shell y en `ps`), no se escribe en el
codigo y no se imprime en ningun log. Ver decision 6 en `DECISIONES.md`.

---

## CLI

```
dian-ubl build    --input <FILE|-> [--output <FILE|->] [--technical-key-file <FILE>] [--explain-cufe]
dian-ubl validate --input <FILE|-> [--format text|json] [--technical-key-file <FILE>]
dian-ubl nit check-digit <NIT>
dian-ubl nit verify <NIT>
```

### `build`

Lee el JSON de entrada, valida, calcula totales y CUFE, y escribe el XML UBL 2.1.

```console
$ export DIAN_TECHNICAL_KEY='TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY'
$ dian-ubl build --input tests/fixtures/minimal.json | head -3
<?xml version="1.0" encoding="UTF-8" standalone="no"?>
<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2" ...>
  <cbc:UBLVersionID>UBL 2.1</cbc:UBLVersionID>
```

Si la factura no es valida, `build` **no** emite XML: escribe el informe de
errores en `stderr` y sale con codigo 1.

```console
$ dian-ubl build --input tests/fixtures/invalid_many_errors.json
/Invoice/AccountingCustomerParty/Party/PartyTaxScheme/RegistrationName: [E-PARTY-001] registration name must not be empty
/Invoice/AccountingSupplierParty/Party/PartyTaxScheme/CompanyID: [E-NIT-002] check digit of NIT `900373115` must be `3`, found `9`
/Invoice/DocumentCurrencyCode: [E-DOC-001] unsupported currency `USD`, only `COP` is allowed
/Invoice/ID: [E-ID-001] invoice number `99A0001` must contain digits only
...
11 error(s) found
$ echo $?
1
```

`--explain-cufe` imprime en `stderr` la cadena exacta que se hasheo. **Revela la
clave tecnica**: es una herramienta de depuracion y el propio texto de ayuda lo
advierte.

### `validate`

```console
$ dian-ubl validate --input /tmp/factura.xml
$ echo $?
0
```

Con `--format json`:

```json
{"valid":false,"error_count":2,"errors":[{"code":"E-LINE-002","path":"/Invoice/InvoiceLine[1]/InvoicedQuantity","message":"quantity must be strictly positive, got `0`"},{"code":"E-TOTAL-003","path":"/Invoice/LegalMonetaryTotal/PayableAmount","message":"payable amount `100.00` differs from tax inclusive amount `119.00`"}]}
```

Si se define `DIAN_TECHNICAL_KEY` (o se pasa `--technical-key-file`), `validate`
recalcula el CUFE y lo compara con el `cbc:UUID` del documento (`E-CUFE-001`). Sin
clave, solo verifica la forma del CUFE (`E-CUFE-002`).

### `nit`

```console
$ dian-ubl nit check-digit 900373115
3
$ dian-ubl nit check-digit 900.373.115
3
$ dian-ubl nit verify 900.373.115-3
ok
$ dian-ubl nit verify 900373115-9
check digit mismatch: expected 3, found 9
$ echo $?
1
```

### Codigos de salida

| Codigo | Significado |
| --- | --- |
| 0 | Exito / documento valido |
| 1 | Se encontraron errores de validacion |
| 2 | Error de uso de la CLI (lo produce `clap`) |
| 3 | Error de E/S o de parseo de la entrada |
| 4 | Clave tecnica ausente o malformada |

Ambos subcomandos aceptan puntos y espacios como separadores. `check-digit`
imprime el DV calculado; si el argumento ya trae uno y no coincide, se reporta el
desacuerdo en vez de imprimir un digito distinto del que el usuario escribio.

`stdout` lleva solo el resultado util (XML o informe). Todo diagnostico va a
`stderr`.

---

## Biblioteca

```rust
use dian_ubl::{TechnicalKey, ValidInvoice, input, xml};

let invoice = input::from_json(&std::fs::read_to_string("factura.json")?)?;
let key = TechnicalKey::from_env()?;

match ValidInvoice::new(invoice, &key) {
    Ok(valid) => {
        println!("CUFE: {}", valid.cufe());
        println!("Total a pagar: {}", valid.totals().payable_amount);
        print!("{}", xml::write_invoice(&valid)?);
    }
    Err(report) => {
        // El informe trae TODOS los errores, ordenados por (ruta, codigo).
        for e in report.errors() {
            eprintln!("{}", e);
        }
    }
}
```

`ValidInvoice` es la unica entrada que acepta el serializador. No hay forma de
pedirle XML a una factura que no paso la validacion.

---

## Formato JSON de entrada

Estricto: cualquier campo desconocido es un error (`deny_unknown_fields`), para
que un `unit_pirce` no se pierda en silencio. Los importes van como **cadenas**
para no pasar por `f64` en ningun momento.

```jsonc
{
  "series": "SETP",                 // opcional; null o ausente = sin prefijo
  "number": "990000001",            // solo digitos
  "issue_date": "2026-03-15",       // YYYY-MM-DD
  "issue_time": "10:30:00-05:00",   // HH:MM:SS con offset obligatorio
  "environment": "test",            // "test" | "production"
  "currency": "COP",                // opcional, por defecto "COP"
  "supplier": { /* Party */ },
  "customer": { /* Party */ },
  "payment_means": {
    "code": "1",                    // "1" contado, "2" credito
    "method_code": "10",            // 10 efectivo, 42 consignacion, 47 transferencia
    "due_date": null                // obligatorio si code == "2"
  },
  "notes": [],
  "lines": [
    {
      "description": "Servicio de consultoria",
      "item_code": "SRV-001",       // opcional
      "quantity": "10",             // hasta 6 decimales
      "unit_code": "94",            // UN/ECE rec. 20
      "unit_price": "1000.00",      // exactamente <= 2 decimales
      "allowance": "0.00",          // descuento de linea; opcional, por defecto "0.00"
      "tax": { "kind": "iva", "rate": "19" }   // o { "kind": "excluded" }
    }
  ]
}
```

`Party`:

```jsonc
{
  "identification": {
    "kind": "nit",                  // civil_registry|identity_card|citizen_id|foreigner_card|
                                    // foreigner_id|nit|passport|foreign_document|nuip
    "number": "900373115",          // solo digitos, sin DV
    "check_digit": 3                // solo para "nit"; null en los demas
  },
  "name": "COMERCIALIZADORA ANDINA SAS",
  "trade_name": "Andina",           // opcional
  "address": {
    "line": "CALLE 100 # 7-33 OFICINA 401",
    "city_code": "11001",           // DANE, 5 digitos
    "city_name": "Bogota D.C.",
    "department_code": "11",        // DANE, 2 digitos
    "department_name": "Bogota D.C.",
    "country_code": "CO"            // ISO 3166-1 alpha-2 en mayusculas
  },
  "email": "facturacion@ejemplo.invalid",   // opcional
  "phone": "6011234567"                     // opcional
}
```

---

## Aritmetica: las reglas exactas

- **`Money` es un `i64` de centavos.** Nada de `f32`/`f64`. El lint
  `clippy::float_arithmetic = "deny"` esta activo en `Cargo.toml`, asi que el
  compilador rechaza cualquier operacion de punto flotante en el crate.
- **Redondeo: half-up (medio hacia arriba, alejandose de cero).**
  `0.005 -> 0.01`, `-0.005 -> -0.01`.
- **Se redondea exactamente dos veces por linea**, en este orden:
  1. `gross = round_half_up(unit_price * quantity)`
  2. `taxable = gross - allowance` (exacto, sin redondeo)
  3. `tax = round_half_up(taxable * rate / 100)`
- **Los totales del documento son sumas exactas de valores ya redondeados.**
  Nunca se re-redondea un total. Ver decision 2 en `DECISIONES.md`.

Totales, con `L` = conjunto de lineas y `E` = lineas excluidas:

```
line_extension_amount  = sum(taxable[l]      for l in L)
allowance_total_amount = sum(allowance[l]    for l in L)
excluded_amount        = sum(taxable[l]      for l in E)
tax_total              = sum(subtotal.tax_amount for subtotal in subtotals)
tax_exclusive_amount   = line_extension_amount
tax_inclusive_amount   = tax_exclusive_amount + tax_total
payable_amount         = tax_inclusive_amount
```

Un `TaxSubtotal` agrupa las lineas **no excluidas** que comparten tarifa; los
grupos salen ordenados por tarifa ascendente. `taxable_amount` y `tax_amount` del
grupo son la suma de los valores de sus lineas.

---

## Reglas de validacion

El validador **nunca corta**: recorre todo y devuelve la lista completa. Una
misma linea con cinco problemas produce cinco errores. Los errores salen
ordenados por `(path, code)`, de modo que la salida es deterministica y
comparable contra un golden.

Las rutas usan nombres de elementos UBL con indices **base 1**, aunque la entrada
haya sido JSON. Ver decision 7.

| Codigo | Ruta tipica | Cuando dispara |
| --- | --- | --- |
| `E-ID-001` | `/Invoice/ID` | `number` vacio o con caracteres que no son digitos |
| `E-ID-002` | `/Invoice/ID` | `series` de mas de 4 caracteres o fuera de `[A-Z0-9]` |
| `E-NIT-001` | `.../PartyTaxScheme/CompanyID` | el numero de documento trae algo que no es digito |
| `E-NIT-002` | `.../PartyTaxScheme/CompanyID` | el DV declarado no coincide con el calculado |
| `E-NIT-003` | `.../PartyTaxScheme/CompanyID` | NIT de mas de 15 digitos |
| `E-PARTY-001` | `.../PartyTaxScheme/RegistrationName` | nombre vacio o solo espacios |
| `E-PARTY-002` | `/Invoice/AccountingSupplierParty/Party/PartyTaxScheme/CompanyID` | el emisor no se identifica con NIT |
| `E-PARTY-003` | `.../Address/Country/IdentificationCode` | codigo de pais que no son 2 letras mayusculas |
| `E-PARTY-004` | `.../Address/ID` o `.../CountrySubentityCode` | codigo DANE con longitud distinta de 5 o 2 |
| `E-PARTY-005` | `.../Contact/ElectronicMail` | correo sin exactamente una `@` entre partes no vacias |
| `E-LINE-001` | `/Invoice` | la factura no tiene lineas |
| `E-LINE-002` | `/Invoice/InvoiceLine[n]/InvoicedQuantity` | cantidad <= 0 |
| `E-LINE-003` | `/Invoice/InvoiceLine[n]/Price/PriceAmount` | precio unitario negativo |
| `E-LINE-004` | `/Invoice/InvoiceLine[n]/Item/Description` | descripcion vacia o solo espacios |
| `E-LINE-005` | `/Invoice/InvoiceLine[n]/AllowanceCharge/Amount` | descuento negativo |
| `E-LINE-006` | `/Invoice/InvoiceLine[n]/AllowanceCharge/Amount` | descuento mayor que el bruto de la linea |
| `E-LINE-007` | `/Invoice/InvoiceLine[n]/TaxTotal/TaxSubtotal/TaxCategory/Percent` | tarifa de IVA fuera de {0, 5, 19} |
| `E-LINE-008` | `/Invoice/InvoiceLine[n]/InvoicedQuantity@unitCode` | `unit_code` vacio |
| `E-TOTAL-001` | `/Invoice/LegalMonetaryTotal/LineExtensionAmount` | difiere de la suma de las lineas |
| `E-TOTAL-002` | `/Invoice/LegalMonetaryTotal/TaxInclusiveAmount` | != `TaxExclusiveAmount + TaxTotal` |
| `E-TOTAL-003` | `/Invoice/LegalMonetaryTotal/PayableAmount` | != `TaxInclusiveAmount` |
| `E-TOTAL-004` | `/Invoice/TaxTotal/TaxSubtotal[n]/TaxAmount` | se aparta de `base * tarifa` mas alla de la tolerancia |
| `E-TOTAL-005` | `/Invoice/TaxTotal/TaxAmount` | != suma de sus subtotales |
| `E-TOTAL-006` | `/Invoice/LegalMonetaryTotal` | desbordamiento monetario al agregar |
| `E-DOC-001` | `/Invoice/DocumentCurrencyCode` | moneda distinta de `COP` |
| `E-DOC-002` | `/Invoice/IssueDate` | fecha fuera de `[2019-01-01, 2099-12-31]` |
| `E-DOC-003` | `/Invoice/IssueTime` | offset distinto de `-05:00` |
| `E-DOC-004` | `/Invoice/PaymentMeans/PaymentDueDate` | pago a credito (`code == "2"`) sin fecha de vencimiento |
| `E-CUFE-001` | `/Invoice/UUID` | el CUFE del documento no coincide con el recalculado |
| `E-CUFE-002` | `/Invoice/UUID` | el CUFE no son 96 caracteres hex en minuscula |
| `E-XML-001` | `/` | el documento no es XML bien formado |
| `E-XML-002` | ruta del elemento faltante | falta un elemento o atributo obligatorio, o su valor no se puede leer (fecha, hora, `ProfileExecutionID`, tipo de documento) |
| `E-XML-003` | `/` | la raiz no es `Invoice` en el namespace UBL 2.1 |
| `E-XML-004` | ruta del importe | un importe no se puede leer como decimal exacto |

Las reglas `E-TOTAL-*` solo pueden dispararse al validar un XML ajeno: una
factura construida por esta biblioteca calcula sus propios totales y por
construccion los cumple. `E-TOTAL-004` usa una tolerancia de **COP 1.00**
(`TAX_RECOMPUTATION_TOLERANCE_MINOR_UNITS = 100`), que es lo que la DIAN admite;
las demas comparaciones de totales son **exactas, tolerancia cero**.

`E-LINE-006` solo se evalua cuando el bruto de la linea **no** es negativo: si el
precio unitario es negativo eso ya lo dice `E-LINE-003`, y comparar un descuento
contra un bruto negativo produciria una segunda queja derivada de la misma causa.
Por la misma razon, un descuento negativo (`E-LINE-005`) tampoco dispara
`E-LINE-006`.

Deliberadamente **no** se valida que la fecha de emision no este en el futuro:
eso metería un reloj dentro de los tests y los volveria no deterministas.

---

## CUFE

```
CUFE = hex_min( SHA-384( UTF-8(
    NumFac ‖ FecFac ‖ HorFac ‖ ValFac ‖ "01" ‖ ValIva ‖ "04" ‖ ValInc
         ‖ "03" ‖ ValIca ‖ ValTot ‖ NitOFE ‖ NumAdq ‖ ClTec ‖ TipoAmbiente
) ) )
```

Sin separadores de ningun tipo. Formato exacto de cada campo:

| Campo | Origen | Formato |
| --- | --- | --- |
| `NumFac` | `series` + `number` | concatenacion literal, sin separador |
| `FecFac` | `issue_date` | `YYYY-MM-DD` |
| `HorFac` | `issue_time` + offset | `HH:MM:SS±HH:MM` (v1 siempre `-05:00`) |
| `ValFac` | `totals.line_extension_amount` | `Money::Display`: 2 decimales, `.`, sin separador de miles |
| `ValIva` | `totals.tax_total` | idem |
| `ValInc` | — | literal `0.00` en v1 (INC fuera de alcance) |
| `ValIca` | — | literal `0.00` en v1 (ICA fuera de alcance) |
| `ValTot` | `totals.payable_amount` | idem |
| `NitOFE` | NIT del emisor, **sin** DV y sin separadores | digitos |
| `NumAdq` | numero de documento del adquiriente, **sin** DV | digitos |
| `ClTec` | clave tecnica | literal |
| `TipoAmbiente` | `environment` | `1` produccion, `2` pruebas |

`cufe_input_string()` devuelve esa cadena tal cual, para poder afirmar sobre ella
en un test sin invertir un hash.

### Vectores de referencia

Con la clave tecnica sintetica `TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY`:

**`tests/fixtures/minimal.json`**

```
cadena: SETP9900000012026-03-1510:30:00-05:0010000.00011900.00040.00030.0011900.00900373115800197268TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY2
CUFE:   d97baa5964b9036a95c62200dd7fae455e8ae0839aa8a5536521e2546b594dae9323e33158472d312cf7eeb95f3dfc1c
```

**`tests/fixtures/mixed_rates.json`**

```
cadena: SETP9900000022026-03-1510:30:00-05:00243209.850119000.00040.00030.00262209.85900373115800197268TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY2
CUFE:   7fdeb555cd6000d415845267a636c94d87727ee9f4ec90238649025edbc0b6f99bc010c88b8e768cfb208d079fbbf334
```

---

## Digito de verificacion del NIT

Algoritmo publico de la DIAN. Pesos aplicados **de derecha a izquierda**:

```
W = [3, 7, 13, 17, 19, 23, 29, 37, 41, 43, 47, 53, 59, 67, 71]
S = sum( digito[i] * W[i] )   con i = 0 para el digito mas a la derecha
r = S mod 11
DV = r          si r < 2
DV = 11 - r     si r >= 2
```

Vectores verificados:

| Base | DV |
| --- | --- |
| `800197268` | 4 |
| `900373115` | 3 |
| `901234567` | 7 |
| `830067907` | 4 |
| `811021438` | 4 |
| `79986152` | 1 |
| `1` | 8 |
| `9` | 6 |
| `0` | 0 |

Los ceros a la izquierda no cambian el DV (`0900373115` -> 3, igual que
`900373115`), porque los pesos se alinean por la derecha.

---

## Serializacion XML

La salida es **byte a byte deterministica**; los golden dependen de ello:

- UTF-8 sin BOM.
- Primera linea exactamente
  `<?xml version="1.0" encoding="UTF-8" standalone="no"?>`.
- Saltos de linea `\n`, indentacion de 2 espacios, un elemento por linea.
- Exactamente un `\n` al final del archivo.
- Los tres namespaces (por defecto, `cac`, `cbc`) se declaran en el elemento raiz
  en ese orden, en una sola linea.
- Todo importe monetario lleva `currencyID="COP"` y se escribe con 2 decimales.
- `cbc:Percent` se escribe con 2 decimales (`19.00`).
- `cbc:InvoicedQuantity` y `cbc:BaseQuantity` se escriben normalizados, sin ceros
  finales (`10`, `3.5`).
- `cbc:AdditionalAccountID` se deriva del tipo de documento: `1` (persona
  juridica) si la identificacion es NIT, `2` (persona natural) en cualquier otro
  caso.
- `cbc:CompanyID` lleva `schemeID` = digito de verificacion (solo para NIT) y
  `schemeName` = codigo DIAN del tipo de documento.
- Los elementos opcionales cuyo valor es `None` **se omiten por completo**; no se
  emiten elementos vacios.
- Una linea `excluded` no emite `cac:TaxTotal` y no aparece en ningun
  `cac:TaxSubtotal`.
- Si no hay ninguna linea gravada, el `cac:TaxTotal` de documento se omite.

### Leer un documento existente

`xml::read_invoice` hace el camino inverso y reconstruye un `Invoice` a partir
del UBL. Un detalle honesto: UBL guarda `cbc:ID` como la **concatenacion** del
prefijo y el consecutivo, asi que al leer hay que volver a separarlos con una
convencion — se toma la racha final de digitos como numero y lo anterior como
serie. Cualquier reparto reproduce el mismo `cbc:ID` y el mismo CUFE, de modo
que el round-trip escribir -> leer -> escribir es byte a byte identico
(`tests/xml_golden.rs::write_read_write_is_a_fixed_point`).

`tests/golden/minimal.xml` es la salida esperada completa para
`tests/fixtures/minimal.json`. Ese archivo es **normativo**: define el orden de
elementos y el formato. Fue escrito a mano en esta fase de especificacion.

---

## Tests

```bash
make check          # fmt + clippy (-D warnings) + toda la suite por defecto
cargo test          # solo los tests
```

La suite por defecto **no necesita red ni Docker** y debe quedar en verde en una
maquina recien clonada.

### Mapa de la suite

| Archivo | Que cubre |
| --- | --- |
| `tests/common/mod.rs` | Andamiaje compartido: fixtures, constructores, diff de lineas. No implementa logica. |
| `tests/money.rs` | `Money`/`Quantity`/`TaxRate`: parseo, `Display`, redondeo half-up, serde. |
| `tests/money_properties.rs` | Propiedades de `proptest` sobre `Money` (asociatividad, neutro, round-trip `Display`/`parse`, orden). |
| `tests/nit.rs` | Digito de verificacion: los 9 vectores del README, ceros a la izquierda, errores de forma. |
| `tests/model.rs` | Catalogos DIAN, `LineAmounts`, `Totals` contra los vectores congelados. |
| `tests/totals_properties.rs` | Invariantes de los totales, incluida la cota de deriva que justifica la tolerancia de `E-TOTAL-004`. |
| `tests/cufe.rs` | Vectores de CUFE (cadena antes que hash), sensibilidad, y no-fuga de `TechnicalKey`. |
| `tests/validate.rs` | Acumulacion de errores, orden `(path, code)`, `to_json`, cada regla semantica. |
| `tests/validate_xml.rs` | `E-TOTAL-*`, `E-CUFE-*` y `E-XML-*`, inalcanzables desde la ruta JSON. |
| `tests/input_json.rs` | Formato de entrada estricto y round-trip `from_json`/`to_json`. |
| `tests/xml_golden.rs` | Golden byte a byte, contrato de formato, idempotencia y round-trip del lector. |
| `tests/cli.rs` | Codigos de salida, separacion `stdout`/`stderr`, `--input -`/`--output -`, `--technical-key-file`. |
| `tests/docker/` | Validacion contra XSD. Detras de la feature `docker-tests`, apagada por defecto. |

Los tests que necesitan controlar `DIAN_TECHNICAL_KEY` **no** usan
`std::env::set_var` (en la edicion 2024 es `unsafe`, y el crate prohibe `unsafe`
en todos los targets): re-ejecutan el propio binario de test, o el binario
`dian-ubl`, con el entorno que necesitan.

### Que se prueba

- **Property-based con `proptest`** sobre la aritmetica monetaria:
  asociatividad y conmutatividad de la suma, que `payable_amount` cuadre siempre
  con la suma de lineas mas impuestos, que `Money` sobreviva el round-trip
  `Display -> parse`, y que no exista perdida por redondeo fuera de los dos
  puntos de redondeo declarados.
- **Regresion con golden files** del XML generado, en `tests/golden/`.
- **Vectores fijos** de NIT y CUFE, los de este README.
- **Tests de CLI** con `assert_cmd`: codigos de salida, separacion
  `stdout`/`stderr`, formato JSON del informe.

Los contraejemplos que `proptest` reduzca quedan junto al archivo de test, como
`tests/<archivo>.proptest-regressions`, y **se versionan**: un fallo encontrado
una vez se vuelve a correr siempre.

### Separacion de los tests que necesitan Docker

La validacion del XML contra los XSD oficiales de UBL 2.1 requiere una imagen de
contenedor. Esos tests viven en `tests/docker/` detras de la feature de cargo
`docker-tests`, **apagada por defecto**:

```bash
cargo test                          # NO compila ni ejecuta nada de tests/docker/
cargo test --features docker-tests  # los incluye; necesita un demonio de contenedores
make docker-test                    # atajo del anterior
```

Cada archivo de `tests/docker/` empieza con `#![cfg(feature = "docker-tests")]`,
de modo que sin la feature el crate de test queda vacio en vez de fallar al
enlazar. CI corre unicamente el perfil por defecto.

---

## Fuera de alcance (v1)

Esto **no existe** en la v1 y no se finge que exista:

- **Firma digital XAdES-EPES.** No se genera `ext:UBLExtensions` ni el bloque
  `ds:Signature`. El XML que produce esta herramienta es estructuralmente
  correcto pero **no es un documento firmado**, y por lo tanto la DIAN lo
  rechazaria en produccion.
- **Bloque `DianExtensions`** (`SoftwareID`, `SoftwareSecurityCode`,
  `AuthorizationProvider`, `QRCode`, `InvoiceControl`). Depende de credenciales
  del software, que no van en un repositorio publico.
- **Envio a los servicios web de la DIAN.** No hay cliente SOAP, ni
  `SendBillSync`, ni `GetStatus`, ni manejo de `ApplicationResponse`.
- **Resolucion de rangos de numeracion.** No se consulta ni se valida que el
  consecutivo caiga dentro de un rango autorizado vigente.
- **Notas debito** (`DebitNote`). La **nota credito** (`CreditNote`) **si** se lee
  y se valida desde la v0.2, con sus reglas `E-CN-*` y su CUDE — ver la seccion
  "Notas credito" mas abajo. Lo que sigue fuera de alcance es *escribir* una nota
  credito: el writer solo produce `Invoice`.
- **Documento soporte, nomina electronica, RADIAN.**
- **Impuestos distintos del IVA**: INC, ICA, bolsas plasticas, retenciones. Sus
  casillas en la formula del CUFE se emiten con `0.00`, que es lo correcto
  cuando no aplican, pero la biblioteca no sabe calcularlos.
- **Monedas distintas de COP** y por tanto `cac:PaymentExchangeRate`.
- **Descuentos y cargos a nivel de documento** (`cac:AllowanceCharge` en la raiz).
  Solo hay descuentos por linea.
- **Anticipos** (`cac:PrepaidPayment`) y `cbc:PayableRoundingAmount`.
- **Generacion del PDF / representacion grafica**, y el codigo QR.
- **Validacion contra los XSD oficiales** en la suite por defecto: eso vive
  detras de `--features docker-tests`.

---

## Licencia

MIT o Apache-2.0, a eleccion de quien lo use.

## Servicio HTTP

`ADR-009` decide que los consumidores del ecosistema hablen con `dian-ubl` por
HTTP y no por FFI. Ese servicio vive detrás de una feature, para que quien solo
quiera la librería o el CLI no tenga que compilar un runtime asíncrono:

```bash
cargo run --features http-server --bin dian-ubl-http
```

Configuración, solo por entorno:

| Variable | Por defecto | Para qué |
|---|---|---|
| `DIAN_UBL_HTTP_ADDR` | `127.0.0.1:8088` | Dirección de escucha. Loopback a propósito: exponerlo tiene que ser un acto deliberado |
| `DIAN_TECHNICAL_KEY` | — | Clave técnica DIAN, para el CUFE de una factura. Sin ella el CUFE solo se revisa de forma, y `GET /salud` lo declara |
| `DIAN_SOFTWARE_PIN` | — | PIN del software registrado, para el CUDE de una nota crédito. Secreto **distinto** de la clave técnica |

La CLI lee las mismas dos variables, y acepta `--technical-key-file` y
`--software-pin-file`. **`validate` y el servicio HTTP dan la misma respuesta sobre
el mismo documento** — ver `DECISIONES.md`, decisión 10.

Para saber qué código *debería* llevar un documento, sin tener que leerlo de un
mensaje de error:

```bash
dian-ubl code --input factura.xml        # imprime su CUFE
dian-ubl code --input nota-credito.xml   # imprime su CUDE
```
| `DIAN_UBL_HTTP_BODY_LIMIT` | `16777216` | Máximo del cuerpo, en bytes |

### Rutas

```
POST /validar-factura            { "xml": "<Invoice>…</Invoice>" }   # o <CreditNote>
  → 200 { "esValido": bool, "errores": [{"codigo","mensaje","ruta"}], "cufe": string|null }

GET  /nit/{numero}/digito-verificacion
  → 200 { "numero", "digitoVerificacion", "nitCompleto" }

GET  /salud
  → 200 { "estado", "version", "verificaCufe", "verificaCude", "documentos", "moneda" }
```

Los nombres de campo son los que ya asumían los dos consumidores escritos antes
de que este servicio existiera —`ValidadorEstructuralPort` en el núcleo NestJS y
`ClienteDianUbl` en el revisor Java—, no los de la librería. El servicio se
adapta a ellos, no al revés.

### Qué es un error y qué no

Un documento que falla la validación responde **200** con `esValido: false` y la
lista de hallazgos. `application/problem+json` (RFC 9457) se reserva para fallas
de la *petición*: cuerpo mal formado, cuerpo sobre el límite, ruta desconocida.
Mezclar las dos obligaría a los consumidores a tratar un resultado normal como
una excepción de transporte.

### Notas crédito

El servicio acepta `Invoice` y `CreditNote`; `GET /salud` publica cuáles en
`documentos`. Una nota crédito corre todas las reglas compartidas más las suyas
propias (`E-CN-001` … `E-CN-007`), y sus rutas se reportan con el prefijo
`/CreditNote`.

Su código único es el **CUDE**, que se construye con el **PIN del software**
(`DIAN_SOFTWARE_PIN`) y no con la clave técnica. Son secretos distintos y el
servicio los declara por separado: `verificaCufe` y `verificaCude`. Un despliegue
puede tener uno y no el otro.

Reglas propias de la nota crédito:

| Código | Qué detecta |
|---|---|
| `E-CN-001` | `cbc:CreditNoteTypeCode` ausente o distinto de `20` / `22` |
| `E-CN-002` | tipo `20` (referencia una factura) sin `cac:BillingReference` |
| `E-CN-003` | tipo `22` (no referencia ninguna) con `cac:BillingReference` |
| `E-CN-004` | tipo `22` sin `cac:InvoicePeriod` |
| `E-CN-005` | el `cbc:UUID` referenciado no es un CUFE bien formado |
| `E-CN-006` | concepto de corrección fuera de los seis de la DIAN |
| `E-CN-007` | concepto `2` (anulación) en una nota que no referencia factura |

**Fuera de alcance, por no haberse podido confirmar:** los valores exactos de
`cbc:CustomizationID` y `cbc:ProfileID` de una nota crédito bajo el Anexo Técnico
1.9. No se validan. Ver `DECISIONES.md`, decisión 9.
