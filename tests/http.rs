//! The HTTP service, exercised through its real router.
//!
//! Every test drives `enrutador()` with `tower::ServiceExt::oneshot`: the actual
//! routes, extractors, limits and error mapping run, but nothing binds a socket.
//! That keeps the suite deterministic and parallel-safe, and it means a test
//! failure points at the handler rather than at the network.
//!
//! What these tests are for is the *contract*. Two consumers were written
//! against an assumed shape before this service existed — the core's
//! `ValidadorEstructuralPort` and the revisor's `ClienteDianUbl`. If a field is
//! renamed or a status changes, both break silently at runtime. Here it breaks
//! loudly at build time.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use dian_ubl::cufe::{SoftwarePin, TechnicalKey};
use dian_ubl::http::{EstadoServicio, enrutador};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

// ---------------------------------------------------------------------------
// Scaffolding
// ---------------------------------------------------------------------------

/// A service that recomputes the CUFE, using the same frozen key the rest of
/// the suite uses.
fn servicio_con_clave() -> axum::Router {
    let clave =
        TechnicalKey::new(common::TEST_TECHNICAL_KEY).expect("la clave de prueba es válida");
    enrutador(EstadoServicio::con_clave(clave))
}

/// A service deployed without the DIAN technical key.
fn servicio_sin_clave() -> axum::Router {
    enrutador(EstadoServicio::sin_clave())
}

async fn pedir(app: axum::Router, peticion: Request<Body>) -> (StatusCode, String, Value) {
    let respuesta = app.oneshot(peticion).await.expect("el router respondió");
    let estado = respuesta.status();
    let tipo = respuesta
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let bytes = respuesta
        .into_body()
        .collect()
        .await
        .expect("el cuerpo se pudo leer")
        .to_bytes();
    let cuerpo: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (estado, tipo, cuerpo)
}

fn post_json(ruta: &str, cuerpo: Value) -> Request<Body> {
    Request::builder()
        .method("POST")
        .uri(ruta)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(cuerpo.to_string()))
        .expect("petición bien formada")
}

fn get(ruta: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(ruta)
        .body(Body::empty())
        .expect("petición bien formada")
}

/// A UBL document that the library considers valid, read from the golden files
/// the rest of the suite already trusts.
fn factura_valida() -> String {
    common::read_golden("minimal.xml")
}

// ---------------------------------------------------------------------------
// POST /validar-factura — el camino feliz
// ---------------------------------------------------------------------------

#[tokio::test]
async fn una_factura_valida_responde_200_con_es_valido_true_y_su_cufe() {
    let (estado, tipo, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": factura_valida() })),
    )
    .await;

    assert_eq!(estado, StatusCode::OK);
    assert!(tipo.starts_with("application/json"), "tipo: {tipo}");
    assert_eq!(cuerpo["esValido"], json!(true));
    assert_eq!(cuerpo["errores"], json!([]));
    assert_eq!(cuerpo["cufe"], json!(common::MINIMAL_CUFE));
}

#[tokio::test]
async fn la_respuesta_trae_exactamente_las_tres_claves_del_puerto() {
    // El puerto del núcleo declara { esValido, errores, cufe }. Una clave de más
    // no rompe a TypeScript, pero sí desalinea el contrato con el revisor Java,
    // que deserializa a un record cerrado.
    let (_, _, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": factura_valida() })),
    )
    .await;

    let objeto = cuerpo.as_object().expect("la respuesta es un objeto");
    let mut claves: Vec<&str> = objeto.keys().map(String::as_str).collect();
    claves.sort_unstable();
    assert_eq!(claves, vec!["cufe", "errores", "esValido"]);
}

// ---------------------------------------------------------------------------
// POST /validar-factura — documento inválido
// ---------------------------------------------------------------------------

#[tokio::test]
async fn un_documento_invalido_es_200_no_4xx() {
    // Esta es la decisión de diseño más fácil de romper por accidente: que un
    // documento con errores responda 400 obligaría a los dos consumidores a
    // tratar un resultado normal como una excepción de transporte.
    let (estado, tipo, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": "<Invoice></Invoice>" })),
    )
    .await;

    assert_eq!(estado, StatusCode::OK);
    assert!(tipo.starts_with("application/json"), "tipo: {tipo}");
    assert_eq!(cuerpo["esValido"], json!(false));
    assert!(
        !cuerpo["errores"]
            .as_array()
            .expect("errores es lista")
            .is_empty(),
        "un documento inválido tiene que traer al menos un error"
    );
}

#[tokio::test]
async fn un_documento_invalido_no_devuelve_cufe() {
    let (_, _, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": "<Invoice></Invoice>" })),
    )
    .await;
    assert_eq!(cuerpo["cufe"], Value::Null);
}

#[tokio::test]
async fn cada_error_trae_codigo_mensaje_y_ruta() {
    let (_, _, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": "<Invoice></Invoice>" })),
    )
    .await;

    for error in cuerpo["errores"].as_array().expect("errores es lista") {
        let objeto = error.as_object().expect("cada error es un objeto");
        let mut claves: Vec<&str> = objeto.keys().map(String::as_str).collect();
        claves.sort_unstable();
        assert_eq!(claves, vec!["codigo", "mensaje", "ruta"]);
        let codigo = error["codigo"].as_str().expect("codigo es texto");
        assert!(
            codigo.starts_with("E-"),
            "el código {codigo} no sigue el formato E-<CATEGORIA>-<numero>"
        );
        assert!(
            !error["mensaje"].as_str().unwrap_or_default().is_empty(),
            "un error sin mensaje no le sirve a nadie"
        );
    }
}

#[tokio::test]
async fn dos_llamadas_iguales_producen_el_mismo_json_byte_a_byte() {
    // El revisor guarda el resultado por documento y lo compara entre periodos.
    // Un orden no determinista de `errores` produciría diferencias fantasma.
    let xml = json!({ "xml": "<Invoice></Invoice>" });
    let (_, _, primera) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", xml.clone()),
    )
    .await;
    let (_, _, segunda) = pedir(servicio_con_clave(), post_json("/validar-factura", xml)).await;
    assert_eq!(primera.to_string(), segunda.to_string());
}

// ---------------------------------------------------------------------------
// POST /validar-factura — peticiones mal formadas
// ---------------------------------------------------------------------------

#[tokio::test]
async fn un_cuerpo_que_no_es_json_es_problem_json() {
    let peticion = Request::builder()
        .method("POST")
        .uri("/validar-factura")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("esto no es json"))
        .expect("petición bien formada");

    let (estado, tipo, cuerpo) = pedir(servicio_con_clave(), peticion).await;
    assert_eq!(estado, StatusCode::BAD_REQUEST);
    assert!(tipo.starts_with("application/problem+json"), "tipo: {tipo}");
    assert_eq!(cuerpo["status"], json!(400));
    assert!(
        cuerpo["type"]
            .as_str()
            .is_some_and(|t| t.starts_with("https://"))
    );
    assert!(!cuerpo["title"].as_str().unwrap_or_default().is_empty());
}

#[tokio::test]
async fn sin_content_type_json_es_415_en_problem_json() {
    let peticion = Request::builder()
        .method("POST")
        .uri("/validar-factura")
        .body(Body::from(r#"{"xml":"<Invoice/>"}"#))
        .expect("petición bien formada");

    let (estado, tipo, _) = pedir(servicio_con_clave(), peticion).await;
    assert_eq!(estado, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert!(tipo.starts_with("application/problem+json"), "tipo: {tipo}");
}

#[tokio::test]
async fn un_xml_vacio_se_rechaza_con_su_propio_problema() {
    let (estado, tipo, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": "   \n  " })),
    )
    .await;

    assert_eq!(estado, StatusCode::BAD_REQUEST);
    assert!(tipo.starts_with("application/problem+json"), "tipo: {tipo}");
    assert!(
        cuerpo["type"]
            .as_str()
            .unwrap_or_default()
            .ends_with("xml-vacio"),
        "type: {}",
        cuerpo["type"]
    );
}

#[tokio::test]
async fn un_cuerpo_sobre_el_limite_es_413_en_problem_json() {
    let clave = TechnicalKey::new(common::TEST_TECHNICAL_KEY).expect("clave válida");
    let app = enrutador(EstadoServicio::con_clave(clave).con_limite_de_cuerpo(256));

    let (estado, tipo, _) = pedir(
        app,
        post_json("/validar-factura", json!({ "xml": "x".repeat(4096) })),
    )
    .await;

    assert_eq!(estado, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(tipo.starts_with("application/problem+json"), "tipo: {tipo}");
}

#[tokio::test]
async fn un_documento_grande_pasa_con_el_limite_por_defecto() {
    // El revisor tiene un fixture de más de 5 MB a propósito. Si el límite por
    // defecto lo rechazara, ese caso fallaría solo en producción.
    let mut xml = factura_valida();
    xml.push_str(&"<!-- relleno -->".repeat(400_000));
    assert!(
        xml.len() > 5 * 1024 * 1024,
        "el documento de prueba mide {}",
        xml.len()
    );

    let (estado, _, _) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": xml })),
    )
    .await;
    assert_ne!(estado, StatusCode::PAYLOAD_TOO_LARGE);
}

// ---------------------------------------------------------------------------
// GET /nit/{numero}/digito-verificacion
// ---------------------------------------------------------------------------

#[tokio::test]
async fn el_digito_de_verificacion_coincide_con_la_libreria() {
    let (estado, _, cuerpo) = pedir(
        servicio_con_clave(),
        get("/nit/900373115/digito-verificacion"),
    )
    .await;

    assert_eq!(estado, StatusCode::OK);
    let esperado = dian_ubl::nit::check_digit("900373115").expect("NIT de prueba válido");
    assert_eq!(cuerpo["numero"], json!("900373115"));
    assert_eq!(cuerpo["digitoVerificacion"], json!(esperado.to_string()));
    assert_eq!(
        cuerpo["nitCompleto"],
        json!(format!("900373115-{esperado}"))
    );
}

#[tokio::test]
async fn un_nit_no_numerico_es_400_en_problem_json() {
    let (estado, tipo, cuerpo) = pedir(
        servicio_con_clave(),
        get("/nit/9003ABC15/digito-verificacion"),
    )
    .await;

    assert_eq!(estado, StatusCode::BAD_REQUEST);
    assert!(tipo.starts_with("application/problem+json"), "tipo: {tipo}");
    assert_eq!(cuerpo["status"], json!(400));
}

// ---------------------------------------------------------------------------
// GET /salud y rutas desconocidas
// ---------------------------------------------------------------------------

#[tokio::test]
async fn salud_dice_que_si_verifica_el_cufe() {
    let (estado, _, cuerpo) = pedir(servicio_con_clave(), get("/salud")).await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(cuerpo["estado"], json!("ok"));
    assert_eq!(cuerpo["verificaCufe"], json!(true));
    assert_eq!(cuerpo["moneda"], json!("COP"));
    assert_eq!(cuerpo["version"], json!(env!("CARGO_PKG_VERSION")));
}

#[tokio::test]
async fn sin_clave_salud_lo_declara_en_vez_de_callarlo() {
    // Un despliegue a medias no puede parecerse a uno completo: sin la clave el
    // CUFE solo se revisa de forma, y el consumidor tiene derecho a saberlo.
    let (_, _, cuerpo) = pedir(servicio_sin_clave(), get("/salud")).await;
    assert_eq!(cuerpo["verificaCufe"], json!(false));
}

#[tokio::test]
async fn sin_clave_una_factura_valida_sigue_validando() {
    let (estado, _, cuerpo) = pedir(
        servicio_sin_clave(),
        post_json("/validar-factura", json!({ "xml": factura_valida() })),
    )
    .await;
    assert_eq!(estado, StatusCode::OK);
    assert_eq!(cuerpo["esValido"], json!(true));
}

#[tokio::test]
async fn una_ruta_desconocida_es_404_en_problem_json() {
    let (estado, tipo, cuerpo) = pedir(servicio_con_clave(), get("/no-existe")).await;
    assert_eq!(estado, StatusCode::NOT_FOUND);
    assert!(tipo.starts_with("application/problem+json"), "tipo: {tipo}");
    assert!(
        cuerpo["detail"]
            .as_str()
            .unwrap_or_default()
            .contains("/validar-factura"),
        "el 404 debería decir qué rutas sí existen"
    );
}

#[tokio::test]
async fn el_estado_del_servicio_nunca_imprime_la_clave() {
    let clave = TechnicalKey::new(common::TEST_TECHNICAL_KEY).expect("clave válida");
    let impreso = format!("{:?}", EstadoServicio::con_clave(clave));
    assert!(
        !impreso.contains(common::TEST_TECHNICAL_KEY),
        "el Debug del estado filtró la clave técnica: {impreso}"
    );
}

// ---------------------------------------------------------------------------
// Nota crédito
// ---------------------------------------------------------------------------
//
// Hasta la v0.1 el servicio rechazaba toda `CreditNote` con `E-XML-003`, y un
// test fijaba ese límite para que levantarlo fuera un acto consciente. Lo fue:
// estos tests lo reemplazan.

/// El servicio con clave técnica y PIN: verifica CUFE y CUDE.
fn servicio_completo() -> axum::Router {
    let clave = TechnicalKey::new(common::TEST_TECHNICAL_KEY).expect("clave válida");
    let pin = SoftwarePin::new(common::TEST_SOFTWARE_PIN).expect("PIN válido");
    enrutador(EstadoServicio::con_clave(clave).con_pin(pin))
}

#[tokio::test]
async fn una_nota_credito_valida_pasa_tambien_con_el_pin_puesto() {
    // Este test es el que faltaba, y su ausencia es la razón por la que un fixture
    // con el CUDE equivocado pasó desapercibido: sin PIN el servicio no puede
    // recalcular el código, así que un documento mal construido se veía verde.
    // Con el PIN, el fixture tiene que sostenerse contra su propio CUDE.
    for fixture in ["credit_note_type20.xml", "credit_note_type22.xml"] {
        let (estado, _, cuerpo) = pedir(
            servicio_completo(),
            post_json(
                "/validar-factura",
                json!({ "xml": common::read_fixture(fixture) }),
            ),
        )
        .await;

        assert_eq!(estado, StatusCode::OK);
        assert_eq!(
            cuerpo["esValido"],
            json!(true),
            "{fixture} con PIN: {}",
            cuerpo["errores"]
        );
    }
}

#[tokio::test]
async fn con_pin_el_servicio_devuelve_el_cude_del_documento() {
    let (_, _, cuerpo) = pedir(
        servicio_completo(),
        post_json(
            "/validar-factura",
            json!({ "xml": common::read_fixture("credit_note_type20.xml") }),
        ),
    )
    .await;
    assert_eq!(cuerpo["cufe"], json!(common::CREDIT_NOTE_20_CUDE));
}

#[tokio::test]
async fn con_pin_una_nota_credito_con_cude_ajeno_se_rechaza() {
    // El caso exacto que se estaba escondiendo: una nota crédito que lleva el CUFE
    // de la factura referenciada en vez de su propio CUDE.
    let xml = common::read_fixture("credit_note_type20.xml")
        .replace(common::CREDIT_NOTE_20_CUDE, common::MINIMAL_CUFE);

    let (estado, _, cuerpo) = pedir(
        servicio_completo(),
        post_json("/validar-factura", json!({ "xml": xml })),
    )
    .await;

    assert_eq!(estado, StatusCode::OK);
    assert_eq!(cuerpo["esValido"], json!(false));
    let codigos: Vec<&str> = cuerpo["errores"]
        .as_array()
        .expect("errores es lista")
        .iter()
        .filter_map(|e| e["codigo"].as_str())
        .collect();
    assert!(codigos.contains(&"E-CUFE-001"), "llegaron: {codigos:?}");
}

#[tokio::test]
async fn una_nota_credito_valida_responde_es_valido_true() {
    let (estado, _, cuerpo) = pedir(
        servicio_con_clave(),
        post_json(
            "/validar-factura",
            json!({ "xml": common::read_fixture("credit_note_type20.xml") }),
        ),
    )
    .await;

    assert_eq!(estado, StatusCode::OK);
    assert_eq!(
        cuerpo["esValido"],
        json!(true),
        "errores: {}",
        cuerpo["errores"]
    );
}

#[tokio::test]
async fn una_nota_credito_con_reglas_rotas_reporta_codigos_e_cn() {
    // Tipo 20 (referencia una factura) al que se le quita la referencia.
    let xml = common::read_fixture("credit_note_type20.xml");
    let inicio = xml
        .find("<cac:BillingReference>")
        .expect("el fixture trae referencia");
    let fin =
        xml.find("</cac:BillingReference>").expect("cierre") + "</cac:BillingReference>".len();
    let sin_referencia = format!("{}{}", &xml[..inicio], &xml[fin..]);

    let (estado, _, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": sin_referencia })),
    )
    .await;

    assert_eq!(estado, StatusCode::OK);
    assert_eq!(cuerpo["esValido"], json!(false));
    let codigos: Vec<&str> = cuerpo["errores"]
        .as_array()
        .expect("errores es lista")
        .iter()
        .filter_map(|e| e["codigo"].as_str())
        .collect();
    assert!(codigos.contains(&"E-CN-002"), "llegaron: {codigos:?}");
}

#[tokio::test]
async fn las_rutas_de_una_nota_credito_no_dicen_invoice() {
    let xml = common::read_fixture("credit_note_type20.xml").replace(
        "<cbc:ResponseCode>1</cbc:ResponseCode>",
        "<cbc:ResponseCode>9</cbc:ResponseCode>",
    );
    let (_, _, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": xml })),
    )
    .await;

    for error in cuerpo["errores"].as_array().expect("errores es lista") {
        let ruta = error["ruta"].as_str().unwrap_or_default();
        assert!(
            !ruta.starts_with("/Invoice"),
            "una nota crédito no puede reportar rutas de factura: {ruta}"
        );
    }
}

#[tokio::test]
async fn una_raiz_desconocida_nombra_los_dos_documentos_aceptados() {
    let (_, _, cuerpo) = pedir(
        servicio_con_clave(),
        post_json("/validar-factura", json!({ "xml": "<Pedido/>" })),
    )
    .await;

    let mensaje = cuerpo["errores"][0]["mensaje"].as_str().unwrap_or_default();
    assert!(mensaje.contains("Invoice"), "mensaje: {mensaje}");
    assert!(mensaje.contains("CreditNote"), "mensaje: {mensaje}");
}

#[tokio::test]
async fn salud_declara_los_dos_secretos_por_separado() {
    // Un despliegue puede tener la clave y no el PIN. Colapsarlos en un solo
    // booleano haría creer que verifica notas crédito cuando no puede.
    let (_, _, solo_clave) = pedir(servicio_con_clave(), get("/salud")).await;
    assert_eq!(solo_clave["verificaCufe"], json!(true));
    assert_eq!(solo_clave["verificaCude"], json!(false));

    let (_, _, completo) = pedir(servicio_completo(), get("/salud")).await;
    assert_eq!(completo["verificaCufe"], json!(true));
    assert_eq!(completo["verificaCude"], json!(true));
}

#[tokio::test]
async fn salud_publica_los_documentos_aceptados() {
    let (_, _, cuerpo) = pedir(servicio_con_clave(), get("/salud")).await;
    assert_eq!(cuerpo["documentos"], json!(["Invoice", "CreditNote"]));
}

#[tokio::test]
async fn el_estado_del_servicio_nunca_imprime_el_pin() {
    let clave = TechnicalKey::new(common::TEST_TECHNICAL_KEY).expect("clave válida");
    let pin = SoftwarePin::new(common::TEST_SOFTWARE_PIN).expect("PIN válido");
    let impreso = format!("{:?}", EstadoServicio::con_clave(clave).con_pin(pin));
    assert!(
        !impreso.contains(common::TEST_SOFTWARE_PIN),
        "el Debug filtró el PIN: {impreso}"
    );
}
