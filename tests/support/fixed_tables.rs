{
    use ::exi::grammar::fixed::*;
    static P0: [Text; 1] = [
        text(""),
    ];
    static L0: [Text; 1] = [
        text("at"),
    ];
    static P1: [Text; 1] = [
        text("xml"),
    ];
    static L1: [Text; 4] = [
        text("base"),
        text("id"),
        text("lang"),
        text("space"),
    ];
    static P2: [Text; 1] = [
        text("xsi"),
    ];
    static L2: [Text; 2] = [
        text("nil"),
        text("type"),
    ];
    static P3: [Text; 0] = [
    ];
    static L3: [Text; 46] = [
        text("ENTITIES"),
        text("ENTITY"),
        text("ID"),
        text("IDREF"),
        text("IDREFS"),
        text("NCName"),
        text("NMTOKEN"),
        text("NMTOKENS"),
        text("NOTATION"),
        text("Name"),
        text("QName"),
        text("anySimpleType"),
        text("anyType"),
        text("anyURI"),
        text("base64Binary"),
        text("boolean"),
        text("byte"),
        text("date"),
        text("dateTime"),
        text("decimal"),
        text("double"),
        text("duration"),
        text("float"),
        text("gDay"),
        text("gMonth"),
        text("gMonthDay"),
        text("gYear"),
        text("gYearMonth"),
        text("hexBinary"),
        text("int"),
        text("integer"),
        text("language"),
        text("long"),
        text("negativeInteger"),
        text("nonNegativeInteger"),
        text("nonPositiveInteger"),
        text("normalizedString"),
        text("positiveInteger"),
        text("short"),
        text("string"),
        text("time"),
        text("token"),
        text("unsignedByte"),
        text("unsignedInt"),
        text("unsignedLong"),
        text("unsignedShort"),
    ];
    static P4: [Text; 0] = [
    ];
    static L4: [Text; 0] = [
    ];
    static P5: [Text; 0] = [
    ];
    static L5: [Text; 16] = [
        text("Code"),
        text("Color"),
        text("Line"),
        text("Mixed"),
        text("Small"),
        text("b"),
        text("bit"),
        text("code"),
        text("color"),
        text("days"),
        text("global"),
        text("hex"),
        text("line"),
        text("p"),
        text("r"),
        text("small"),
    ];
    static URIS: [UriEntry; 6] = [
        uri("", &P0, &L0),
        uri("http://www.w3.org/XML/1998/namespace", &P1, &L1),
        uri("http://www.w3.org/2001/XMLSchema-instance", &P2, &L2),
        uri("http://www.w3.org/2001/XMLSchema", &P3, &L3),
        uri("urn:o", &P4, &L4),
        uri("urn:t", &P5, &L5),
    ];
    static V47: [Text; 2] = [
        text("red"),
        text("\"\\ é"),
    ];
    static SIMPLE: [Representation; 52] = [
        list(1),
        Representation::String { charset: None },
        Representation::String { charset: None },
        Representation::String { charset: None },
        list(3),
        Representation::String { charset: None },
        Representation::String { charset: None },
        list(6),
        Representation::String { charset: None },
        Representation::String { charset: None },
        Representation::String { charset: None },
        Representation::String { charset: None },
        Representation::String { charset: None },
        Representation::String { charset: None },
        Representation::Binary(BinaryKind::Base64),
        Representation::Boolean { pattern: false },
        Representation::Integer(IntegerRep::Bounded { min: -128, max: 127 }),
        Representation::DateTime(DateTimeKind::Date),
        Representation::DateTime(DateTimeKind::DateTime),
        Representation::Decimal,
        Representation::Float,
        Representation::String { charset: None },
        Representation::Float,
        Representation::DateTime(DateTimeKind::GDay),
        Representation::DateTime(DateTimeKind::GMonth),
        Representation::DateTime(DateTimeKind::GMonthDay),
        Representation::DateTime(DateTimeKind::GYear),
        Representation::DateTime(DateTimeKind::GYearMonth),
        Representation::Binary(BinaryKind::Hex),
        Representation::Integer(IntegerRep::Signed),
        Representation::Integer(IntegerRep::Signed),
        Representation::String { charset: None },
        Representation::Integer(IntegerRep::Signed),
        Representation::Integer(IntegerRep::Signed),
        Representation::Integer(IntegerRep::Unsigned),
        Representation::Integer(IntegerRep::Signed),
        Representation::String { charset: None },
        Representation::Integer(IntegerRep::Unsigned),
        Representation::Integer(IntegerRep::Signed),
        Representation::String { charset: None },
        Representation::DateTime(DateTimeKind::Time),
        Representation::String { charset: None },
        Representation::Integer(IntegerRep::Bounded { min: 0, max: 255 }),
        Representation::Integer(IntegerRep::Unsigned),
        Representation::Integer(IntegerRep::Unsigned),
        Representation::Integer(IntegerRep::Unsigned),
        Representation::Integer(IntegerRep::Bounded { min: -5, max: 9 }),
        enumeration(&V47, 41),
        string(&['\'', '\\', 'a', 'b', 'c']),
        Representation::String { charset: None },
        list(17),
        Representation::Boolean { pattern: true },
    ];
    static WHITE_SPACE: [WhiteSpace; 52] = [
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Collapse,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Collapse,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Replace,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
        WhiteSpace::Collapse,
        WhiteSpace::Preserve,
        WhiteSpace::Replace,
        WhiteSpace::Preserve,
        WhiteSpace::Preserve,
    ];
    static T0: [IProd; 2] = [
        ch(Some(0), 1),
        EE,
    ];
    static T1: [IProd; 2] = [
        ch(Some(1), 1),
        EE,
    ];
    static T2: [IProd; 2] = [
        ch(Some(2), 1),
        EE,
    ];
    static T3: [IProd; 2] = [
        ch(Some(3), 1),
        EE,
    ];
    static T4: [IProd; 2] = [
        ch(Some(4), 1),
        EE,
    ];
    static T5: [IProd; 2] = [
        ch(Some(5), 1),
        EE,
    ];
    static T6: [IProd; 2] = [
        ch(Some(6), 1),
        EE,
    ];
    static T7: [IProd; 2] = [
        ch(Some(7), 1),
        EE,
    ];
    static T8: [IProd; 2] = [
        ch(Some(8), 1),
        EE,
    ];
    static T9: [IProd; 2] = [
        ch(Some(9), 1),
        EE,
    ];
    static T10: [IProd; 2] = [
        ch(Some(10), 1),
        EE,
    ];
    static T11: [IProd; 2] = [
        ch(Some(11), 1),
        EE,
    ];
    static T12: [IProd; 7] = [
        at_any(0),
        se_any(1),
        EE,
        ch(Some(12), 1),
        se_any(1),
        EE,
        ch(Some(12), 1),
    ];
    static T13: [IProd; 2] = [
        ch(Some(13), 1),
        EE,
    ];
    static T14: [IProd; 2] = [
        ch(Some(14), 1),
        EE,
    ];
    static T15: [IProd; 2] = [
        ch(Some(15), 1),
        EE,
    ];
    static T16: [IProd; 2] = [
        ch(Some(16), 1),
        EE,
    ];
    static T17: [IProd; 2] = [
        ch(Some(17), 1),
        EE,
    ];
    static T18: [IProd; 2] = [
        ch(Some(18), 1),
        EE,
    ];
    static T19: [IProd; 2] = [
        ch(Some(19), 1),
        EE,
    ];
    static T20: [IProd; 2] = [
        ch(Some(20), 1),
        EE,
    ];
    static T21: [IProd; 2] = [
        ch(Some(21), 1),
        EE,
    ];
    static T22: [IProd; 2] = [
        ch(Some(22), 1),
        EE,
    ];
    static T23: [IProd; 2] = [
        ch(Some(23), 1),
        EE,
    ];
    static T24: [IProd; 2] = [
        ch(Some(24), 1),
        EE,
    ];
    static T25: [IProd; 2] = [
        ch(Some(25), 1),
        EE,
    ];
    static T26: [IProd; 2] = [
        ch(Some(26), 1),
        EE,
    ];
    static T27: [IProd; 2] = [
        ch(Some(27), 1),
        EE,
    ];
    static T28: [IProd; 2] = [
        ch(Some(28), 1),
        EE,
    ];
    static T29: [IProd; 2] = [
        ch(Some(29), 1),
        EE,
    ];
    static T30: [IProd; 2] = [
        ch(Some(30), 1),
        EE,
    ];
    static T31: [IProd; 2] = [
        ch(Some(31), 1),
        EE,
    ];
    static T32: [IProd; 2] = [
        ch(Some(32), 1),
        EE,
    ];
    static T33: [IProd; 2] = [
        ch(Some(33), 1),
        EE,
    ];
    static T34: [IProd; 2] = [
        ch(Some(34), 1),
        EE,
    ];
    static T35: [IProd; 2] = [
        ch(Some(35), 1),
        EE,
    ];
    static T36: [IProd; 2] = [
        ch(Some(36), 1),
        EE,
    ];
    static T37: [IProd; 2] = [
        ch(Some(37), 1),
        EE,
    ];
    static T38: [IProd; 2] = [
        ch(Some(38), 1),
        EE,
    ];
    static T39: [IProd; 2] = [
        ch(Some(39), 1),
        EE,
    ];
    static T40: [IProd; 2] = [
        ch(Some(40), 1),
        EE,
    ];
    static T41: [IProd; 2] = [
        ch(Some(41), 1),
        EE,
    ];
    static T42: [IProd; 2] = [
        ch(Some(42), 1),
        EE,
    ];
    static T43: [IProd; 2] = [
        ch(Some(43), 1),
        EE,
    ];
    static T44: [IProd; 2] = [
        ch(Some(44), 1),
        EE,
    ];
    static T45: [IProd; 2] = [
        ch(Some(45), 1),
        EE,
    ];
    static T46: [IProd; 2] = [
        ch(Some(48), 1),
        EE,
    ];
    static T47: [IProd; 2] = [
        ch(Some(47), 1),
        EE,
    ];
    static T48: [IProd; 2] = [
        ch(Some(49), 1),
        EE,
    ];
    static T49: [IProd; 7] = [
        at_any(0),
        se(5, 5, 9, 1),
        EE,
        ch(Some(12), 1),
        se(5, 5, 9, 1),
        EE,
        ch(Some(12), 1),
    ];
    static T50: [IProd; 2] = [
        ch(Some(46), 1),
        EE,
    ];
    static T51: [IProd; 21] = [
        at(0, 0, Some(18), 1),
        at_uri(4, 0),
        se(5, 15, 1, 3),
        at_uri(4, 1),
        se(5, 15, 1, 3),
        se(5, 15, 1, 3),
        se(5, 8, 2, 4),
        se(5, 8, 2, 4),
        se(5, 7, 3, 5),
        se(5, 12, 4, 6),
        se(5, 12, 4, 6),
        se(5, 9, 5, 7),
        se(5, 6, 6, 8),
        se(5, 11, 7, 9),
        se(5, 13, 8, 10),
        se_uri(4, 11),
        se_any(12),
        EE,
        se_any(12),
        EE,
        EE,
    ];
    static T52: [IProd; 2] = [
        ch(Some(50), 1),
        EE,
    ];
    static T53: [IProd; 2] = [
        ch(Some(51), 1),
        EE,
    ];
    static T54: [IProd; 42] = [
        at(0, 0, Some(18), 0),
        at(5, 10, Some(19), 0),
        at_any(0),
        se(5, 5, 9, 2),
        se(5, 6, 6, 2),
        se(5, 7, 3, 2),
        se(5, 8, 2, 2),
        se(5, 9, 5, 2),
        se(5, 11, 7, 2),
        se(5, 12, 4, 2),
        se(5, 13, 8, 2),
        se(5, 14, 0, 2),
        se(5, 15, 11, 2),
        se_any(2),
        EE,
        ch(None, 2),
        se(5, 5, 9, 2),
        se(5, 6, 6, 2),
        se(5, 7, 3, 2),
        se(5, 8, 2, 2),
        se(5, 9, 5, 2),
        se(5, 11, 7, 2),
        se(5, 12, 4, 2),
        se(5, 13, 8, 2),
        se(5, 14, 0, 2),
        se(5, 15, 11, 2),
        se_any(2),
        EE,
        ch(None, 2),
        se(5, 5, 9, 2),
        se(5, 6, 6, 2),
        se(5, 7, 3, 2),
        se(5, 8, 2, 2),
        se(5, 9, 5, 2),
        se(5, 11, 7, 2),
        se(5, 12, 4, 2),
        se(5, 13, 8, 2),
        se(5, 14, 0, 2),
        se(5, 15, 11, 2),
        se_any(2),
        EE,
        ch(None, 2),
    ];
    static TYPES: [TypeDef; 55] = [
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "ENTITIES")), prods: table(&T0), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(0)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "ENTITY")), prods: table(&T1), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(1)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "ID")), prods: table(&T2), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(2)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "IDREF")), prods: table(&T3), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(3)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "IDREFS")), prods: table(&T4), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(4)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "NCName")), prods: table(&T5), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(5), ty(3), ty(2), ty(1)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "NMTOKEN")), prods: table(&T6), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(6)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "NMTOKENS")), prods: table(&T7), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(7)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "NOTATION")), prods: table(&T8), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(8)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "Name")), prods: table(&T9), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(9), ty(5), ty(3), ty(2), ty(1)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "QName")), prods: table(&T10), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(10)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "anySimpleType")), prods: table(&T11), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(11), ty(50), ty(48), ty(47), ty(46), ty(45), ty(42), ty(44), ty(43), ty(41), ty(31), ty(9), ty(5), ty(3), ty(2), ty(1), ty(6), ty(40), ty(39), ty(36), ty(38), ty(16), ty(37), ty(35), ty(33), ty(34), ty(32), ty(29), ty(30), ty(28), ty(27), ty(26), ty(25), ty(24), ty(23), ty(22), ty(21), ty(20), ty(19), ty(18), ty(17), ty(15), ty(14), ty(13), ty(10), ty(8), ty(7), ty(4), ty(0)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "anyType")), prods: table(&T12), ends: table(&[4, 7]), content: 1, castable: true, casts: table(const { &[ty(12), ty(50), ty(49), ty(48), ty(47), ty(46), ty(45), ty(42), ty(44), ty(43), ty(41), ty(31), ty(9), ty(5), ty(3), ty(2), ty(1), ty(6), ty(40), ty(39), ty(36), ty(38), ty(16), ty(37), ty(35), ty(33), ty(34), ty(32), ty(29), ty(30), ty(28), ty(27), ty(26), ty(25), ty(24), ty(23), ty(22), ty(21), ty(20), ty(19), ty(18), ty(17), ty(15), ty(14), ty(13), ty(11), ty(10), ty(8), ty(7), ty(4), ty(0)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "anyURI")), prods: table(&T13), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(13)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "base64Binary")), prods: table(&T14), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(14)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "boolean")), prods: table(&T15), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(15)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "byte")), prods: table(&T16), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(16)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "date")), prods: table(&T17), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(17)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "dateTime")), prods: table(&T18), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(18)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "decimal")), prods: table(&T19), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(19), ty(50), ty(45), ty(42), ty(44), ty(43), ty(38), ty(16), ty(37), ty(35), ty(33), ty(34), ty(32), ty(29), ty(30)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "double")), prods: table(&T20), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(20)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "duration")), prods: table(&T21), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(21)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "float")), prods: table(&T22), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(22)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "gDay")), prods: table(&T23), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(23)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "gMonth")), prods: table(&T24), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(24)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "gMonthDay")), prods: table(&T25), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(25)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "gYear")), prods: table(&T26), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(26)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "gYearMonth")), prods: table(&T27), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(27)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "hexBinary")), prods: table(&T28), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(28)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "int")), prods: table(&T29), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(29), ty(50), ty(38), ty(16)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "integer")), prods: table(&T30), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(30), ty(50), ty(45), ty(42), ty(44), ty(43), ty(38), ty(16), ty(37), ty(35), ty(33), ty(34), ty(32), ty(29)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "language")), prods: table(&T31), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(31)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "long")), prods: table(&T32), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(32), ty(50), ty(38), ty(16), ty(29)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "negativeInteger")), prods: table(&T33), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(33)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "nonNegativeInteger")), prods: table(&T34), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(34), ty(45), ty(42), ty(44), ty(43), ty(37)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "nonPositiveInteger")), prods: table(&T35), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(35), ty(33)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "normalizedString")), prods: table(&T36), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(36), ty(48), ty(47), ty(41), ty(31), ty(9), ty(5), ty(3), ty(2), ty(1), ty(6)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "positiveInteger")), prods: table(&T37), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(37)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "short")), prods: table(&T38), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(38), ty(16)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "string")), prods: table(&T39), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(39), ty(48), ty(47), ty(46), ty(41), ty(31), ty(9), ty(5), ty(3), ty(2), ty(1), ty(6), ty(36)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "time")), prods: table(&T40), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(40)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "token")), prods: table(&T41), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(41), ty(47), ty(31), ty(9), ty(5), ty(3), ty(2), ty(1), ty(6)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "unsignedByte")), prods: table(&T42), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(42)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "unsignedInt")), prods: table(&T43), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(43), ty(45), ty(42)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "unsignedLong")), prods: table(&T44), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(44), ty(45), ty(42), ty(43)] }), base: None },
        TypeDef { name: Some(name("http://www.w3.org/2001/XMLSchema", "unsignedShort")), prods: table(&T45), ends: table(&[1, 2]), content: 0, castable: true, casts: table(const { &[ty(45), ty(42)] }), base: None },
        TypeDef { name: Some(name("urn:t", "Code")), prods: table(&T46), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(46)] }), base: None },
        TypeDef { name: Some(name("urn:t", "Color")), prods: table(&T47), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(47)] }), base: None },
        TypeDef { name: Some(name("urn:t", "Line")), prods: table(&T48), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(48)] }), base: None },
        TypeDef { name: Some(name("urn:t", "Mixed")), prods: table(&T49), ends: table(&[4, 7]), content: 1, castable: false, casts: table(const { &[ty(49)] }), base: None },
        TypeDef { name: Some(name("urn:t", "Small")), prods: table(&T50), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[ty(50)] }), base: None },
        TypeDef { name: None, prods: table(&T51), ends: table(&[3, 5, 6, 7, 10, 11, 12, 13, 14, 15, 18, 20, 21]), content: 2, castable: false, casts: table(const { &[] }), base: None },
        TypeDef { name: None, prods: table(&T52), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[] }), base: None },
        TypeDef { name: None, prods: table(&T53), ends: table(&[1, 2]), content: 0, castable: false, casts: table(const { &[] }), base: None },
        TypeDef { name: None, prods: table(&T54), ends: table(&[16, 29, 42]), content: 1, castable: true, casts: table(const { &[ty(0), ty(1), ty(2), ty(3), ty(4), ty(5), ty(6), ty(7), ty(8), ty(9), ty(10), ty(11), ty(12), ty(13), ty(14), ty(15), ty(16), ty(17), ty(18), ty(19), ty(20), ty(21), ty(22), ty(23), ty(24), ty(25), ty(26), ty(27), ty(28), ty(29), ty(30), ty(31), ty(32), ty(33), ty(34), ty(35), ty(36), ty(37), ty(38), ty(39), ty(40), ty(41), ty(42), ty(43), ty(44), ty(45), ty(46), ty(47), ty(48), ty(49), ty(50)] }), base: None },
    ];
    static ELEMENTS: [ElemDef; 12] = [
        element(name("urn:t", "r"), 5, 14, 51, false),
        element(name("urn:t", "small"), 5, 15, 50, true),
        element(name("urn:t", "color"), 5, 8, 47, false),
        element(name("urn:t", "code"), 5, 7, 46, false),
        element(name("urn:t", "line"), 5, 12, 48, false),
        element(name("urn:t", "days"), 5, 9, 52, false),
        element(name("urn:t", "bit"), 5, 6, 53, false),
        element(name("urn:t", "hex"), 5, 11, 28, false),
        element(name("urn:t", "p"), 5, 13, 49, false),
        element(name("urn:t", "b"), 5, 5, 49, false),
        element(name("urn:t", "small"), 5, 15, 39, false),
        element(name("urn:t", "small"), 5, 15, 54, true),
    ];
    static SCHEMA: Schema = Schema {
        simple: table(&SIMPLE),
        white_space: table(&WHITE_SPACE),
        simple_names: table(&[]),
        simple_meta: table(&[]),
        types: table(&TYPES),
        elements: table(&ELEMENTS),
        globals: table(const { &[element_id(0), element_id(10)] }),
        fragment: table(const { &[element_id(9), element_id(6), element_id(3), element_id(2), element_id(5), element_id(7), element_id(4), element_id(8), element_id(0), element_id(11)] }),
        relaxed: Some(ty(54)),
        closed: false,
        builtin_only: false,
        attributes: table(const { &[attribute(5, 10, 19)] }),
        substitutions: table(&[]),
    };
    ::exi::Result::Ok(set(&URIS, &SCHEMA))
}
