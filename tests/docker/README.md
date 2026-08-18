# Tests que necesitan un runtime de contenedores

Los tests de este directorio validan el XML generado contra los XSD oficiales
de UBL 2.1 usando una imagen con `xmllint`. Requieren un demonio de contenedores
en marcha y por eso viven detras de la feature `docker-tests`, que esta
**apagada por defecto**.

- `cargo test` -> no compila ni ejecuta nada de aqui. Verde sin Docker.
- `cargo test --features docker-tests` -> los incluye.

Cada archivo `.rs` de este directorio debe empezar con:

```rust
#![cfg(feature = "docker-tests")]
```

de modo que sin la feature el crate de test quede vacio en vez de fallar al
enlazar.
