/// Defines the functions of a module.
///
/// Each is a Rust function that returns `Result<T, String>` for the stated `T`; the error is the message of the
/// finding `wasm.error`. For wasm32 it is also exported under its name with the ABI around it. `call(function, input)`
/// is that same path natively, for tests: the encoded output, or `None` if there is no such function.
///
/// Use it once per crate: it exports the ABI version too.
#[macro_export]
macro_rules! exports {
    ($(
        $(#[$meta:meta])*
        fn $name:ident($($param:ident: $type:ty),* $(,)?) -> $result:ty $body:block
    )+) => {
        $(
            $(#[$meta])*
            #[allow(non_snake_case, reason = "the name of the declaration in Zap")]
            pub fn $name($($param: $type),*) -> ::core::result::Result<$result, ::std::string::String> $body
        )+

        /// The encoded output of the function with this name for an encoded map of its parameters.
        pub fn call(
            function: &str,
            input: &[u8],
        ) -> ::core::option::Option<::core::result::Result<::std::vec::Vec<u8>, ::std::string::String>> {
            $(
                if function == ::core::stringify!($name) {
                    let run = |input: &[u8]| {
                        let input = $crate::Cbor::from_bytes(input).map_err(|e| e.message())?;
                        let names: &[&str] = &[$(::core::stringify!($param)),*];
                        let mut _values = $crate::record_fields(&input, names)
                            .map_err(|e| e.message())?
                            .into_iter();
                        $(
                            let $param = $crate::next_field::<$type>(&mut _values, ::core::stringify!($param))
                                .map_err(|e| e.message())?;
                        )*
                        let result: $result = self::$name($($param),*)?;
                        ::core::result::Result::Ok($crate::Encode::encode(&result).to_bytes())
                    };
                    return ::core::option::Option::Some(run(input));
                }
            )+
            ::core::option::Option::None
        }

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        #[allow(unsafe_code, reason = "exported symbols; the names are unique in the module or it does not link")]
        const _: () = {
            #[unsafe(no_mangle)]
            extern "C" fn zap_abi_version() -> i32 {
                $crate::VERSION
            }
            $(
                const _: () = {
                    #[allow(non_snake_case, reason = "the name of the declaration in Zap")]
                    #[unsafe(no_mangle)]
                    extern "C" fn $name(len: i32) -> i32 {
                        $crate::runtime::run(len, |input| {
                            self::call(::core::stringify!($name), input)
                                .unwrap_or_else(|| ::core::result::Result::Err(::std::string::String::new()))
                        })
                    }
                };
            )+
        };
    };
}

/// Defines structs with the encoding of a Zap struct with these fields.
#[macro_export]
macro_rules! record {
    ($(
        $(#[$meta:meta])*
        $vis:vis struct $name:ident { $($(#[$field_meta:meta])* $field:ident: $type:ty),* $(,)? }
    )+) => {$(
        $(#[$meta])*
        $vis struct $name { $($(#[$field_meta])* pub $field: $type),* }

        impl $crate::Encode for $name {
            fn encode(&self) -> $crate::Cbor {
                $crate::Cbor::map::<&str>([
                    $((::core::stringify!($field), $crate::Encode::encode(&self.$field))),*
                ])
            }
        }
        impl $crate::Decode for $name {
            fn decode(item: &$crate::Cbor) -> ::core::result::Result<$name, $crate::AbiError> {
                let mut _values =
                    $crate::record_fields(item, &[$(::core::stringify!($field)),*])?.into_iter();
                ::core::result::Result::Ok($name {
                    $($field: $crate::next_field(&mut _values, ::core::stringify!($field))?),*
                })
            }
        }
    )+};
}

/// Defines enums with the encoding of a Zap enum with these variants: `plain`, `named { a: A }`, and positional data
/// with a name for each value, `inner(n: i64)`, which is `inner(i64)` in Rust.
#[macro_export]
macro_rules! variants {
    ($(
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {$(
            $variant:ident
            $({ $($field:ident: $type:ty),* $(,)? })?
            $(( $($item:ident: $item_type:ty),* $(,)? ))?
        ),* $(,)?}
    )+) => {$(
        $(#[$meta])*
        #[allow(non_camel_case_types, reason = "the names of the variants in Zap")]
        $vis enum $name {
            $($variant $({ $($field: $type),* })? $(( $($item_type),* ))?),*
        }

        impl $crate::Encode for $name {
            fn encode(&self) -> $crate::Cbor {
                let (name, data) = match self {$(
                    $name::$variant $({ $($field),* })? $(( $($item),* ))? => {
                        let _data = $crate::VariantData::None;
                        $(let _data = $crate::VariantData::Named($crate::Cbor::map::<&str>([
                            $((::core::stringify!($field), $crate::Encode::encode($field))),*
                        ]));)?
                        $(let _data = $crate::VariantData::Positional(::std::vec![
                            $($crate::Encode::encode($item)),*
                        ]);)?
                        (::core::stringify!($variant), _data)
                    }
                )*};
                $crate::Encode::encode(&$crate::Variant { name: name.to_owned(), data })
            }
        }
        impl $crate::Decode for $name {
            fn decode(item: &$crate::Cbor) -> ::core::result::Result<$name, $crate::AbiError> {
                let variant = <$crate::Variant as $crate::Decode>::decode(item)?;
                $(
                    if variant.name == ::core::stringify!($variant) {
                        let _data = &variant.data;
                        $(
                            let mut _values = $crate::named_data(_data, &[$(::core::stringify!($field)),*])?
                                .into_iter();
                            $(let $field = $crate::next_field(&mut _values, ::core::stringify!($field))?;)*
                        )?
                        $(
                            let mut _values =
                                $crate::positional_data(_data, [$(::core::stringify!($item)),*].len())?.into_iter();
                            $(let $item = $crate::next_field(&mut _values, ::core::stringify!($item))?;)*
                        )?
                        return ::core::result::Result::Ok(
                            $name::$variant $({ $($field),* })? $(( $($item),* ))?
                        );
                    }
                )*
                ::core::result::Result::Err($crate::AbiError::mismatch(
                    variant.name,
                    ::core::concat!("a variant of ", ::core::stringify!($name)),
                    "another name",
                ))
            }
        }
    )+};
}
