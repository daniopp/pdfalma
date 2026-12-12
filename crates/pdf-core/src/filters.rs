//! Decodifica dei filtri di stream supportati.

use crate::limits::Limits;
use crate::object::{Dictionary, Name, Object};
use crate::Error;
use alloc::vec;
use alloc::vec::Vec;

const FLATE_DECODE: &str = "FlateDecode";

/// Applica `/Filter` e verifica `/DecodeParms`, restituendo i byte decodificati.
pub(crate) fn decode(
    dictionary: &Dictionary,
    raw: &[u8],
    limits: &Limits,
) -> Result<Vec<u8>, Error> {
    let filters = collect_filters(dictionary)?;
    check_predictor(dictionary)?;

    let mut data = raw.to_vec();
    for filter in &filters {
        if filter.as_str() == FLATE_DECODE {
            data = inflate(&data, limits)?;
        } else {
            return Err(Error::UnsupportedFilter);
        }
    }
    Ok(data)
}

fn collect_filters(dictionary: &Dictionary) -> Result<Vec<Name>, Error> {
    match dictionary.get("Filter") {
        None | Some(Object::Null) => Ok(Vec::new()),
        Some(Object::Name(name)) => Ok(vec![name.clone()]),
        Some(Object::Array(items)) => {
            let mut filters = Vec::new();
            for item in items {
                match item {
                    Object::Name(name) => filters.push(name.clone()),
                    _ => return Err(Error::Syntax),
                }
            }
            Ok(filters)
        }
        Some(_) => Err(Error::Syntax),
    }
}

fn check_predictor(dictionary: &Dictionary) -> Result<(), Error> {
    match dictionary.get("DecodeParms") {
        None | Some(Object::Null) => Ok(()),
        Some(Object::Dictionary(parameters)) => check_predictor_dictionary(parameters),
        Some(Object::Array(parameters)) => {
            for parameter in parameters {
                match parameter {
                    Object::Null => {}
                    Object::Dictionary(inner) => check_predictor_dictionary(inner)?,
                    _ => return Err(Error::Syntax),
                }
            }
            Ok(())
        }
        Some(_) => Err(Error::Syntax),
    }
}

fn check_predictor_dictionary(dictionary: &Dictionary) -> Result<(), Error> {
    match dictionary.get("Predictor") {
        None => Ok(()),
        Some(Object::Integer(predictor)) if *predictor <= 1 => Ok(()),
        Some(Object::Integer(_)) => Err(Error::UnsupportedPredictor),
        Some(_) => Err(Error::Syntax),
    }
}

fn inflate(data: &[u8], limits: &Limits) -> Result<Vec<u8>, Error> {
    // Il limite è passato al decoder: nessuna bomba può superare max_stream_size.
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, limits.max_stream_size).map_err(
        |error| {
            if error.status == miniz_oxide::inflate::TINFLStatus::HasMoreOutput {
                Error::LimitExceeded
            } else {
                Error::Syntax
            }
        },
    )
}
