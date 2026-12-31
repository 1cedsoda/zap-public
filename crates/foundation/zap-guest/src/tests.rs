use crate::{Cbor, Decode, Encode, Quantity, exports, record, variants};

variants! {
    #[derive(Clone, Debug, PartialEq)]
    pub enum Layer { top, inner(n: i64), span(from: i64, to: i64), core { name: String, er: Quantity } }
}

record! {
    #[derive(Clone, Debug, PartialEq)]
    pub struct Stack { layers: Vec<Layer>, flex: bool }
}

exports! {
    /// The number of layers.
    fn Count(stack: Stack, more: i64) -> i64 {
        if stack.flex {
            return Err("no flex".to_owned());
        }
        Ok(stack.layers.len() as i64 + more)
    }
    fn nothing() -> bool { Ok(true) }
}

fn stack(flex: bool) -> Stack {
    Stack {
        layers: vec![
            Layer::top,
            Layer::inner(2),
            Layer::span(1, 3),
            Layer::core {
                name: "FR4".to_owned(),
                er: Quantity::point(4),
            },
        ],
        flex,
    }
}

#[test]
fn structs_and_variants_have_the_encoding_of_the_spec() {
    let value = stack(false).encode();
    let layers = Cbor::Array(vec![
        Cbor::text("top"),
        Cbor::map([("inner", vec![2i64].encode())]),
        Cbor::map([("span", vec![1i64, 3].encode())]),
        Cbor::map([(
            "core",
            Cbor::map([("name", "FR4".encode()), ("er", Quantity::point(4).encode())]),
        )]),
    ]);
    assert_eq!(
        value,
        Cbor::map([("layers", layers), ("flex", Cbor::Bool(false))])
    );
    assert_eq!(Stack::decode(&value).unwrap(), stack(false));
}

#[test]
fn a_call_decodes_its_parameters_by_name() {
    let input = |flex| Cbor::map([("more", 3i64.encode()), ("stack", stack(flex).encode())]).to_bytes();
    assert_eq!(call("Count", &input(false)), Some(Ok(7i64.encode().to_bytes())));
    assert_eq!(call("Count", &input(true)), Some(Err("no flex".to_owned())));
    assert_eq!(
        call("nothing", &Cbor::map::<&str>([]).to_bytes()),
        Some(Ok(vec![0xf5]))
    );
    assert_eq!(call("other", &input(false)), None);
}

#[test]
fn drift_between_declaration_and_module_is_named() {
    let error = |input: Cbor| call("Count", &input.to_bytes()).unwrap().unwrap_err();
    assert_eq!(
        error(Cbor::map([("stack", stack(false).encode())])),
        "more: expected a value, found none"
    );
    assert_eq!(
        error(Cbor::map([("extra", Cbor::Null)])),
        "extra: expected no such name, found nothing"
    );
    let unknown = Cbor::map([("layers", vec!["bottom"].encode()), ("flex", Cbor::Bool(true))]);
    assert_eq!(
        error(Cbor::map([("stack", unknown), ("more", 1i64.encode())])),
        "stack.layers.0.bottom: expected a variant of Layer, found another name"
    );
}
