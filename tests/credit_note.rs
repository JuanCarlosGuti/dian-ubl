//! Nota crédito: lectura, reglas propias y CUDE.
//!
//! Una nota crédito comparte con la factura las partes, los totales y los
//! impuestos, y se diferencia en cuatro cosas que esta suite vigila: el elemento
//! raíz, el nombre de la línea y de la cantidad, las reglas `E-CN-*` que no
//! existen para una factura, y el código único, que se construye con el common::TEST_SOFTWARE_PIN del
//! software y no con la clave técnica.
//!
//! Los fixtures se derivan del golden de la factura a propósito: si el golden
//! cambia, la nota crédito cambia con él y estas pruebas no se quedan mirando un
//! documento que ya nadie emite.

mod common;

use dian_ubl::cufe::{SoftwarePin, TechnicalKey, cude_input_string, cufe_input_string};
use dian_ubl::model::DocumentKind;
use dian_ubl::validate::{ValidationCode, validate_xml, validate_xml_with};
use dian_ubl::xml::{read_document, read_invoice};

fn tipo20() -> String {
    common::read_fixture("credit_note_type20.xml")
}

fn tipo22() -> String {
    common::read_fixture("credit_note_type22.xml")
}

fn codigos(xml: &str) -> Vec<String> {
    validate_xml(xml, None)
        .errors()
        .iter()
        .map(|e| e.code.to_string())
        .collect()
}

// ---------------------------------------------------------------------------
// Lectura
// ---------------------------------------------------------------------------

#[test]
fn una_nota_credito_valida_no_reporta_nada() {
    assert_eq!(codigos(&tipo20()), Vec::<String>::new());
    assert_eq!(codigos(&tipo22()), Vec::<String>::new());
}

#[test]
fn read_document_reconoce_el_tipo_y_llena_los_campos_propios() {
    let parsed = read_document(&tipo20()).expect("la nota crédito tipo 20 se lee");
    assert_eq!(parsed.kind, DocumentKind::CreditNote);

    let fields = parsed
        .credit_note
        .expect("una nota crédito trae sus campos");
    assert_eq!(fields.type_code.as_deref(), Some("20"));
    assert_eq!(fields.discrepancy_code.as_deref(), Some("1"));

    let reference = fields
        .billing_reference
        .expect("el tipo 20 referencia factura");
    assert_eq!(reference.id, "SETP990000001");
    assert_eq!(reference.uuid, common::MINIMAL_CUFE);
    assert_eq!(reference.uuid_scheme.as_deref(), Some("CUFE-SHA384"));
    assert_eq!(reference.issue_date.as_deref(), Some("2026-03-15"));
}

#[test]
fn una_factura_leida_con_read_document_no_trae_campos_de_nota_credito() {
    let parsed = read_document(&common::read_golden("minimal.xml")).expect("la factura se lee");
    assert_eq!(parsed.kind, DocumentKind::Invoice);
    assert!(parsed.credit_note.is_none());
}

#[test]
fn read_invoice_sigue_rechazando_una_nota_credito() {
    // Compatibilidad hacia atrás: quien pidió explícitamente una factura debe
    // seguir recibiendo el mismo rechazo de siempre, no una sorpresa.
    let report = read_invoice(&tipo20()).expect_err("read_invoice solo acepta facturas");
    assert_eq!(report.len(), 1);
    assert_eq!(report.errors()[0].code, ValidationCode::UnexpectedRoot);
    assert!(
        report.errors()[0].message.contains("must be `Invoice`"),
        "mensaje: {}",
        report.errors()[0].message
    );
}

#[test]
fn las_rutas_reportadas_llevan_el_prefijo_del_documento() {
    // Un hallazgo sobre una nota crédito que diga `/Invoice/...` manda al lector
    // a buscar en un documento que no existe.
    let roto = tipo20().replace(
        "<cbc:PayableAmount currencyID=\"COP\">11900.00</cbc:PayableAmount>",
        "<cbc:PayableAmount currencyID=\"COP\">999999.00</cbc:PayableAmount>",
    );
    let report = validate_xml(&roto, None);
    assert!(!report.is_empty(), "el total alterado debería reportarse");
    for error in report.errors() {
        assert!(
            error.path.starts_with("/CreditNote"),
            "la ruta `{}` no lleva el prefijo del documento",
            error.path
        );
    }
}

// ---------------------------------------------------------------------------
// E-CN-001: el tipo
// ---------------------------------------------------------------------------

#[test]
fn sin_credit_note_type_code_es_e_cn_001() {
    let xml = tipo20().replace("<cbc:CreditNoteTypeCode>20</cbc:CreditNoteTypeCode>", "");
    assert!(codigos(&xml).contains(&"E-CN-001".to_owned()));
}

#[test]
fn un_tipo_desconocido_es_e_cn_001() {
    let xml = tipo20().replace(
        "<cbc:CreditNoteTypeCode>20</cbc:CreditNoteTypeCode>",
        "<cbc:CreditNoteTypeCode>99</cbc:CreditNoteTypeCode>",
    );
    assert!(codigos(&xml).contains(&"E-CN-001".to_owned()));
}

#[test]
fn el_tipo_91_del_esquema_viejo_se_nombra_en_el_mensaje() {
    // Un documento con `91` viene de una versión superada del esquema. Decirlo
    // convierte un rechazo desconcertante en un diagnóstico.
    let xml = tipo20().replace(
        "<cbc:CreditNoteTypeCode>20</cbc:CreditNoteTypeCode>",
        "<cbc:CreditNoteTypeCode>91</cbc:CreditNoteTypeCode>",
    );
    let report = validate_xml(&xml, None);
    let mensaje = report
        .errors()
        .iter()
        .find(|e| e.code == ValidationCode::InvalidCreditNoteType)
        .map(|e| e.message.clone())
        .expect("se esperaba E-CN-001");
    assert!(mensaje.contains("superseded"), "mensaje: {mensaje}");
}

// ---------------------------------------------------------------------------
// E-CN-002 / E-CN-003 / E-CN-004: lo que cada tipo exige y prohíbe
// ---------------------------------------------------------------------------

#[test]
fn un_tipo_20_sin_billing_reference_es_e_cn_002() {
    let xml = quitar_bloque(
        &tipo20(),
        "<cac:BillingReference>",
        "</cac:BillingReference>",
    );
    assert!(codigos(&xml).contains(&"E-CN-002".to_owned()));
}

#[test]
fn un_tipo_22_con_billing_reference_es_e_cn_003() {
    // El documento se declara sin referencia y trae una: una de las dos afirma
    // algo falso, y un validador de esquema no puede verlo.
    let xml = tipo22().replace(
        "<cac:InvoicePeriod>",
        &format!(
            "<cac:BillingReference><cac:InvoiceDocumentReference><cbc:ID>SETP990000001</cbc:ID>\
             <cbc:UUID schemeName=\"CUFE-SHA384\">{}</cbc:UUID>\
             </cac:InvoiceDocumentReference></cac:BillingReference><cac:InvoicePeriod>",
            common::MINIMAL_CUFE
        ),
    );
    assert!(codigos(&xml).contains(&"E-CN-003".to_owned()));
}

#[test]
fn un_tipo_22_sin_invoice_period_es_e_cn_004() {
    let xml = quitar_bloque(&tipo22(), "<cac:InvoicePeriod>", "</cac:InvoicePeriod>");
    assert!(codigos(&xml).contains(&"E-CN-004".to_owned()));
}

#[test]
fn con_el_tipo_ilegible_no_se_reportan_las_reglas_de_emparejamiento() {
    // Sin saber si es 20 o 22 no se puede decir ni "te falta la referencia" ni
    // "te sobra": reportar las dos sería ruido que esconde el problema real.
    let xml = quitar_bloque(
        &tipo20(),
        "<cac:BillingReference>",
        "</cac:BillingReference>",
    )
    .replace("<cbc:CreditNoteTypeCode>20</cbc:CreditNoteTypeCode>", "");
    let codes = codigos(&xml);
    assert!(codes.contains(&"E-CN-001".to_owned()));
    assert!(
        !codes.contains(&"E-CN-002".to_owned()),
        "códigos: {codes:?}"
    );
    assert!(
        !codes.contains(&"E-CN-003".to_owned()),
        "códigos: {codes:?}"
    );
}

// ---------------------------------------------------------------------------
// E-CN-005: el CUFE de la factura referenciada
// ---------------------------------------------------------------------------

#[test]
fn una_referencia_con_cufe_mal_formado_es_e_cn_005() {
    let xml = tipo20().replace(common::MINIMAL_CUFE, "no-es-un-cufe");
    assert!(codigos(&xml).contains(&"E-CN-005".to_owned()));
}

#[test]
fn una_referencia_con_cufe_en_mayusculas_es_e_cn_005() {
    // Mayúsculas producen un digest distinto byte a byte; aceptarlas haría que
    // dos documentos que apuntan a la misma factura no se pudieran cruzar.
    let xml = tipo20().replace(common::MINIMAL_CUFE, &common::MINIMAL_CUFE.to_uppercase());
    assert!(codigos(&xml).contains(&"E-CN-005".to_owned()));
}

// ---------------------------------------------------------------------------
// E-CN-006 / E-CN-007: el concepto de corrección
// ---------------------------------------------------------------------------

#[test]
fn un_concepto_fuera_de_la_lista_es_e_cn_006() {
    let xml = tipo20().replace(
        "<cbc:ResponseCode>1</cbc:ResponseCode>",
        "<cbc:ResponseCode>7</cbc:ResponseCode>",
    );
    assert!(codigos(&xml).contains(&"E-CN-006".to_owned()));
}

#[test]
fn los_seis_conceptos_de_la_dian_se_aceptan() {
    for code in ["1", "2", "3", "4", "5", "6"] {
        let xml = tipo20().replace(
            "<cbc:ResponseCode>1</cbc:ResponseCode>",
            &format!("<cbc:ResponseCode>{code}</cbc:ResponseCode>"),
        );
        let codes = codigos(&xml);
        assert!(
            !codes.contains(&"E-CN-006".to_owned()),
            "el concepto {code} debería aceptarse; llegaron {codes:?}"
        );
    }
}

#[test]
fn anular_una_factura_que_no_se_referencia_es_e_cn_007() {
    let xml = tipo22().replace(
        "<cbc:ResponseCode>1</cbc:ResponseCode>",
        "<cbc:ResponseCode>2</cbc:ResponseCode>",
    );
    assert!(codigos(&xml).contains(&"E-CN-007".to_owned()));
}

#[test]
fn anular_una_factura_referenciada_es_valido() {
    let xml = tipo20().replace(
        "<cbc:ResponseCode>1</cbc:ResponseCode>",
        "<cbc:ResponseCode>2</cbc:ResponseCode>",
    );
    assert!(!codigos(&xml).contains(&"E-CN-007".to_owned()));
}

// ---------------------------------------------------------------------------
// Las reglas compartidas siguen aplicando
// ---------------------------------------------------------------------------

#[test]
fn una_nota_credito_con_totales_que_no_cuadran_reporta_e_total() {
    // Solo el total del documento (la primera aparición), no el de la línea:
    // así el declarado deja de cuadrar con la suma recalculada.
    let xml = tipo20().replacen(
        "<cbc:LineExtensionAmount currencyID=\"COP\">10000.00</cbc:LineExtensionAmount>",
        "<cbc:LineExtensionAmount currencyID=\"COP\">123456.00</cbc:LineExtensionAmount>",
        1,
    );
    let codes = codigos(&xml);
    assert!(
        codes.iter().any(|c| c.starts_with("E-TOTAL-")),
        "las reglas de totales deben aplicar también a una nota crédito; llegaron {codes:?}"
    );
}

// ---------------------------------------------------------------------------
// CUDE: el common::TEST_SOFTWARE_PIN, no la clave técnica
// ---------------------------------------------------------------------------

#[test]
fn el_cude_y_el_cufe_solo_difieren_en_el_secreto() {
    // Esta es la propiedad que define al CUDE. Si alguien reordena un campo,
    // esta comparación lo detecta sin tener que revertir un digest.
    let parsed = read_document(&tipo20()).expect("la nota crédito se lee");
    let totals = parsed.invoice.totals().expect("los totales se calculan");

    let key = TechnicalKey::new(common::TEST_TECHNICAL_KEY).expect("clave válida");
    let pin =
        SoftwarePin::new(common::TEST_SOFTWARE_PIN).expect("common::TEST_SOFTWARE_PIN válido");

    let con_clave = cufe_input_string(&parsed.invoice, &totals, &key).expect("cadena CUFE");
    let con_pin = cude_input_string(&parsed.invoice, &totals, &pin).expect("cadena CUDE");

    assert_eq!(
        con_clave.replace(common::TEST_TECHNICAL_KEY, common::TEST_SOFTWARE_PIN),
        con_pin,
        "el CUDE debe ser el CUFE con la clave técnica sustituida por el common::TEST_SOFTWARE_PIN"
    );
}

#[test]
fn el_fixture_lleva_su_propio_cude_no_el_cufe_de_la_factura() {
    // Esta es la regresión que motivó el arreglo: los dos fixtures llevaban en su
    // `cbc:UUID` de raíz el CUFE de `minimal.xml`, es decir el código de la factura
    // referenciada, no el suyo. Con el PIN el servicio lo reportaba; sin él, no, y
    // la suite pasaba en verde sobre un documento mal construido.
    let pin = SoftwarePin::new(common::TEST_SOFTWARE_PIN).expect("PIN válido");

    for (fixture, cude) in [
        ("credit_note_type20.xml", common::CREDIT_NOTE_20_CUDE),
        ("credit_note_type22.xml", common::CREDIT_NOTE_22_CUDE),
    ] {
        let xml = common::read_fixture(fixture);
        assert!(
            xml.contains(cude),
            "{fixture} no lleva su CUDE `{cude}` en la raíz"
        );
        assert!(
            !xml.contains(&format!(
                "schemeID=\"2\" schemeName=\"CUFE-SHA384\">{}",
                common::MINIMAL_CUFE
            )),
            "{fixture} sigue llevando el CUFE de la factura como si fuera su código"
        );
        let report = validate_xml_with(&xml, None, Some(&pin));
        assert!(
            report.is_valid(),
            "{fixture} debería ser válido con su propio CUDE; llegó {:?}",
            report.codes()
        );
    }
}

#[test]
fn los_dos_fixtures_tienen_cude_distinto() {
    // Comparten todo salvo el `cbc:ID`. Que sus CUDE difieran demuestra que el
    // identificador participa en el digest; si alguien lo sacara de la fórmula,
    // este test lo vería.
    assert_ne!(common::CREDIT_NOTE_20_CUDE, common::CREDIT_NOTE_22_CUDE);
}

#[test]
fn el_tipo_de_nota_no_entra_en_el_cude() {
    // Propiedad de la fórmula de la DIAN, no un descuido: el CUDE se construye con
    // importes, fechas, NIT y el PIN — ni el `CreditNoteTypeCode` ni la referencia
    // a la factura participan. Se fija aquí porque es justo lo que alguien
    // "corregiría" mal más adelante.
    let parsed = read_document(&tipo20()).expect("se lee");
    let totals = parsed.invoice.totals().expect("totales");
    let pin = SoftwarePin::new(common::TEST_SOFTWARE_PIN).expect("PIN válido");
    let original = cude_input_string(&parsed.invoice, &totals, &pin).expect("cadena");

    let como_22 = tipo20().replace(
        "<cbc:CreditNoteTypeCode>20</cbc:CreditNoteTypeCode>",
        "<cbc:CreditNoteTypeCode>22</cbc:CreditNoteTypeCode>",
    );
    let parsed22 = read_document(&como_22).expect("se lee");
    let totals22 = parsed22.invoice.totals().expect("totales");
    let cambiado = cude_input_string(&parsed22.invoice, &totals22, &pin).expect("cadena");

    assert_eq!(original, cambiado);
}

#[test]
fn sin_pin_un_cude_equivocado_no_se_puede_reportar() {
    // Un documento cuyo CUDE no corresponde a su contenido. Sin PIN no hay con qué
    // recalcularlo, así que solo se revisa la forma — y decir "válido" sería
    // exactamente tan honesto como el servicio puede ser sin el secreto.
    let roto = tipo20().replace(common::CREDIT_NOTE_20_CUDE, &"a".repeat(96));
    let report = validate_xml_with(&roto, None, None);
    assert!(
        !report.codes().contains(&ValidationCode::CufeMismatch),
        "sin PIN no se puede afirmar que el CUDE esté mal"
    );
}

#[test]
fn con_pin_un_cude_equivocado_se_reporta_como_cude() {
    let pin = SoftwarePin::new(common::TEST_SOFTWARE_PIN).expect("PIN válido");
    let roto = tipo20().replace(common::CREDIT_NOTE_20_CUDE, &"a".repeat(96));
    let report = validate_xml_with(&roto, None, Some(&pin));
    assert!(report.codes().contains(&ValidationCode::CufeMismatch));

    let mensaje = report
        .errors()
        .iter()
        .find(|e| e.code == ValidationCode::CufeMismatch)
        .map(|e| e.message.clone())
        .unwrap_or_default();
    assert!(
        mensaje.contains("CUDE") && !mensaje.contains("CUFE"),
        "el mensaje debe hablar de CUDE y no de CUFE: {mensaje}"
    );
}

#[test]
fn el_pin_nunca_se_imprime() {
    let pin =
        SoftwarePin::new(common::TEST_SOFTWARE_PIN).expect("common::TEST_SOFTWARE_PIN válido");
    assert!(!format!("{pin:?}").contains(common::TEST_SOFTWARE_PIN));
    assert!(!format!("{pin}").contains(common::TEST_SOFTWARE_PIN));
}

// ---------------------------------------------------------------------------

/// Quita un bloque XML completo, incluido su cierre.
fn quitar_bloque(xml: &str, abre: &str, cierra: &str) -> String {
    let inicio = xml
        .find(abre)
        .unwrap_or_else(|| panic!("no se encontró {abre}"));
    let fin = xml
        .find(cierra)
        .unwrap_or_else(|| panic!("no se encontró {cierra}"))
        + cierra.len();
    let mut resultado = String::with_capacity(xml.len());
    resultado.push_str(&xml[..inicio]);
    resultado.push_str(&xml[fin..]);
    resultado
}
