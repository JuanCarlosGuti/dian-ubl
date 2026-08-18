# Archivos golden

Cada `<fixture>.xml` de este directorio es la salida esperada, byte a byte, de:

```
DIAN_TECHNICAL_KEY='TEST-TECHNICAL-KEY-NOT-A-REAL-DIAN-KEY' \
  cargo run --quiet -- build --input tests/fixtures/<fixture>.json
```

La clave tecnica usada es sintetica y esta fijada en el codigo de test; no es
una credencial real de la DIAN.

## Que cubre cada uno

| Golden | Que ejercita |
| --- | --- |
| `minimal.xml` | Caso base: una linea al 19 %, sin descuento, pago de contado, sin notas. Cliente sin datos de contacto (comprueba que los opcionales ausentes se omiten). |
| `mixed_rates.xml` | Todo lo que `minimal.xml` no puede: `cac:AllowanceCharge` de linea, subtotal al 0 % (exento), linea `excluida` **sin** `cac:TaxTotal`, varios `cbc:Note`, `cbc:PaymentDueDate`, cantidad con decimales (`3.5`) y `unitCode` distinto de `94`. |

## Procedencia

Ambos archivos fueron escritos **a mano** durante la fase de especificacion,
antes de que existiera el serializador, y revisados uno a uno contra las reglas
de formato del README y de `DECISIONES.md` (decision 5). Son **normativos**: no
son una foto de lo que el codigo produce hoy, sino la definicion de lo que debe
producir. Si el serializador no los reproduce, el que esta mal es el
serializador.

## Regenerar

Para regenerar los golden despues de un cambio **deliberado** del serializador:

```
UPDATE_GOLDEN=1 cargo test --test xml_golden
```

El test debe **fallar** cuando `UPDATE_GOLDEN` no esta definido y la salida
difiere; el propio `tests/xml_golden.rs` incluye un test
(`the_golden_mechanism_refuses_to_pass_on_a_difference`) que comprueba esa
propiedad, porque un golden que se autoactualiza en silencio no es un test.

Regenerar sin revisar el diff derrota el proposito del archivo.
