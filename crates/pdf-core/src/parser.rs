//! Lexer e parser degli oggetti diretti PDF.

use crate::limits::Limits;
use crate::object::{Dictionary, Name, Object, Reference, Stream};
use crate::{filters, Error};
use alloc::string::String;
use alloc::vec::Vec;

/// Byte considerati spazi bianchi dalla specifica PDF.
pub(crate) fn is_whitespace(byte: u8) -> bool {
    matches!(byte, 0x00 | 0x09 | 0x0A | 0x0C | 0x0D | 0x20)
}

/// Delimitatori che terminano un token regolare.
pub(crate) fn is_delimiter(byte: u8) -> bool {
    matches!(
        byte,
        b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
    )
}

fn is_regular(byte: u8) -> bool {
    !is_whitespace(byte) && !is_delimiter(byte)
}

/// Valore numerico letto dal flusso di byte.
enum Number {
    Integer(i64),
    Real(f64),
}

/// Cursore sui byte di un documento, con i limiti anti-bomba applicati.
pub(crate) struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
    origin: usize,
    limits: &'a Limits,
}

impl<'a> Cursor<'a> {
    pub(crate) const fn new(data: &'a [u8], position: usize, limits: &'a Limits) -> Self {
        Self {
            data,
            position,
            origin: position,
            limits,
        }
    }

    pub(crate) const fn position(&self) -> usize {
        self.position
    }

    pub(crate) fn seek(&mut self, position: usize) {
        self.position = position;
    }

    pub(crate) fn peek(&self) -> Option<u8> {
        self.data.get(self.position).copied()
    }

    pub(crate) fn peek_at(&self, distance: usize) -> Option<u8> {
        self.data.get(self.position + distance).copied()
    }

    pub(crate) fn advance(&mut self, distance: usize) -> Result<(), Error> {
        let end = self
            .position
            .checked_add(distance)
            .ok_or(Error::UnexpectedEndOfInput)?;
        if end > self.data.len() {
            return Err(Error::UnexpectedEndOfInput);
        }
        self.position = end;
        Ok(())
    }

    pub(crate) fn starts_with(&self, keyword: &[u8]) -> bool {
        self.data
            .get(self.position..)
            .is_some_and(|rest| rest.starts_with(keyword))
    }

    /// Salta spazi bianchi e commenti `% ... EOL`.
    pub(crate) fn skip_whitespace(&mut self) -> Result<(), Error> {
        loop {
            match self.peek() {
                Some(byte) if is_whitespace(byte) => self.position += 1,
                Some(b'%') => {
                    self.position += 1;
                    while let Some(byte) = self.peek() {
                        self.position += 1;
                        if byte == b'\n' || byte == b'\r' {
                            break;
                        }
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    /// Consuma una keyword, verificando che sia delimitata.
    pub(crate) fn expect_keyword(&mut self, keyword: &[u8]) -> Result<(), Error> {
        if !self.starts_with(keyword) {
            return Err(Error::Syntax);
        }
        if self
            .peek_at(keyword.len())
            .is_some_and(|byte| !is_whitespace(byte) && !is_delimiter(byte))
        {
            return Err(Error::Syntax);
        }
        self.advance(keyword.len())
    }

    /// Legge un intero senza segno ammesso solo dove la specifica lo prevede.
    pub(crate) fn parse_integer(&mut self) -> Result<i64, Error> {
        match self.parse_number()? {
            Number::Integer(value) => Ok(value),
            Number::Real(_) => Err(Error::Syntax),
        }
    }

    /// Consuma esattamente `length` byte e li restituisce.
    pub(crate) fn take(&mut self, length: usize) -> Result<&'a [u8], Error> {
        let end = self
            .position
            .checked_add(length)
            .ok_or(Error::UnexpectedEndOfInput)?;
        let slice = self
            .data
            .get(self.position..end)
            .ok_or(Error::UnexpectedEndOfInput)?;
        self.position = end;
        Ok(slice)
    }

    fn parse_number(&mut self) -> Result<Number, Error> {
        let start = self.position;
        if matches!(self.peek(), Some(b'+' | b'-')) {
            self.position += 1;
        }
        let digits_start = self.position;
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.position += 1;
        }
        let mut real = false;
        if self.peek() == Some(b'.') {
            real = true;
            self.position += 1;
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.position += 1;
            }
        }
        if self.position == digits_start {
            return Err(Error::Syntax);
        }

        let text = core::str::from_utf8(self.data.get(start..self.position).ok_or(Error::Syntax)?)
            .map_err(|_| Error::Syntax)?;
        if real {
            let value = text.parse::<f64>().map_err(|_| Error::Syntax)?;
            // Un letterale che sborda in `inf` non è rappresentabile nel modello.
            if value.is_finite() {
                Ok(Number::Real(value))
            } else {
                Err(Error::LimitExceeded)
            }
        } else {
            text.parse::<i64>()
                .map(Number::Integer)
                .map_err(|_| Error::Syntax)
        }
    }

    /// Verifica il budget di byte consumati dall'oggetto in costruzione.
    fn check_object_budget(&self) -> Result<(), Error> {
        if self.position.saturating_sub(self.origin) > self.limits.max_object_size {
            return Err(Error::LimitExceeded);
        }
        Ok(())
    }

    fn parse_name(&mut self) -> Result<Name, Error> {
        self.advance(1)?;
        let mut text = String::new();
        while let Some(byte) = self.peek() {
            self.check_object_budget()?;
            if !is_regular(byte) {
                break;
            }
            if byte == b'#' {
                let high = self.peek_at(1).and_then(hex_value).ok_or(Error::Syntax)?;
                let low = self.peek_at(2).and_then(hex_value).ok_or(Error::Syntax)?;
                text.push(char::from((high << 4) | low));
                self.advance(3)?;
            } else {
                text.push(char::from(byte));
                self.advance(1)?;
            }
        }
        Ok(Name::new(text))
    }

    fn parse_literal_string(&mut self) -> Result<Vec<u8>, Error> {
        self.advance(1)?;
        let mut bytes = Vec::new();
        let mut depth = 1_u32;
        loop {
            self.check_object_budget()?;
            let byte = self.peek().ok_or(Error::UnexpectedEndOfInput)?;
            self.advance(1)?;
            match byte {
                b'\\' => {
                    let escaped = self.peek().ok_or(Error::UnexpectedEndOfInput)?;
                    self.advance(1)?;
                    match escaped {
                        b'n' => bytes.push(b'\n'),
                        b'r' => bytes.push(b'\r'),
                        b't' => bytes.push(b'\t'),
                        b'b' => bytes.push(0x08),
                        b'f' => bytes.push(0x0C),
                        b'\r' => {
                            if self.peek() == Some(b'\n') {
                                self.advance(1)?;
                            }
                        }
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut value = u32::from(escaped - b'0');
                            for _ in 0..2 {
                                match self.peek() {
                                    Some(digit @ b'0'..=b'7') => {
                                        value = value * 8 + u32::from(digit - b'0');
                                        self.advance(1)?;
                                    }
                                    _ => break,
                                }
                            }
                            bytes.push(u8::try_from(value & 0xFF).map_err(|_| Error::Syntax)?);
                        }
                        other => bytes.push(other),
                    }
                }
                b'(' => depth += 1,
                b')' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(bytes);
                    }
                }
                other => bytes.push(other),
            }
        }
    }

    fn parse_hex_string(&mut self) -> Result<Vec<u8>, Error> {
        self.advance(1)?;
        let mut bytes = Vec::new();
        let mut pending: Option<u8> = None;
        loop {
            self.check_object_budget()?;
            self.skip_whitespace()?;
            match self.peek().ok_or(Error::UnexpectedEndOfInput)? {
                b'>' => {
                    self.advance(1)?;
                    if let Some(high) = pending {
                        bytes.push(high << 4);
                    }
                    return Ok(bytes);
                }
                byte => {
                    let value = hex_value(byte).ok_or(Error::Syntax)?;
                    self.advance(1)?;
                    match pending.take() {
                        Some(high) => bytes.push((high << 4) | value),
                        None => pending = Some(value),
                    }
                }
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Vec<Object>, Error> {
        self.advance(1)?;
        let mut items = Vec::new();
        loop {
            self.skip_whitespace()?;
            match self.peek().ok_or(Error::UnexpectedEndOfInput)? {
                b']' => {
                    self.advance(1)?;
                    return Ok(items);
                }
                _ => items.push(self.parse_object(depth + 1)?),
            }
        }
    }

    fn parse_dictionary(&mut self, depth: usize) -> Result<Dictionary, Error> {
        self.advance(2)?;
        let mut entries = Vec::new();
        loop {
            self.skip_whitespace()?;
            if self.starts_with(b">>") {
                self.advance(2)?;
                return Ok(Dictionary::new(entries));
            }
            if self.peek() != Some(b'/') {
                return Err(Error::Syntax);
            }
            let key = self.parse_name()?;
            let value = self.parse_object(depth + 1)?;
            entries.push((key, value));
        }
    }

    fn parse_number_or_reference(&mut self) -> Result<Object, Error> {
        match self.parse_number()? {
            Number::Real(value) => Ok(Object::Real(value)),
            Number::Integer(first) => {
                let checkpoint = self.position;
                if let Some(reference) = self.try_reference_tail(first)? {
                    return Ok(reference);
                }
                self.seek(checkpoint);
                Ok(Object::Integer(first))
            }
        }
    }

    fn try_reference_tail(&mut self, object: i64) -> Result<Option<Object>, Error> {
        let checkpoint = self.position;
        self.skip_whitespace()?;
        if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.seek(checkpoint);
            return Ok(None);
        }
        let Ok(Number::Integer(generation)) = self.parse_number() else {
            self.seek(checkpoint);
            return Ok(None);
        };
        self.skip_whitespace()?;
        if self.peek() != Some(b'R') {
            self.seek(checkpoint);
            return Ok(None);
        }
        let after = self.peek_at(1);
        if after.is_some_and(|byte| !is_whitespace(byte) && !is_delimiter(byte)) {
            self.seek(checkpoint);
            return Ok(None);
        }
        self.advance(1)?;
        let object = u32::try_from(object).map_err(|_| Error::Syntax)?;
        let generation = u16::try_from(generation).map_err(|_| Error::Syntax)?;
        Ok(Some(Object::Reference(Reference::new(object, generation))))
    }

    /// Parsa un oggetto diretto, con controllo di profondità e dimensione.
    pub(crate) fn parse_object(&mut self, depth: usize) -> Result<Object, Error> {
        if depth > self.limits.max_nesting_depth {
            return Err(Error::LimitExceeded);
        }
        self.check_object_budget()?;
        self.skip_whitespace()?;
        match self.peek().ok_or(Error::UnexpectedEndOfInput)? {
            b'n' => {
                self.expect_keyword(b"null")?;
                Ok(Object::Null)
            }
            b't' => {
                self.expect_keyword(b"true")?;
                Ok(Object::Bool(true))
            }
            b'f' => {
                self.expect_keyword(b"false")?;
                Ok(Object::Bool(false))
            }
            b'/' => self.parse_name().map(Object::Name),
            b'(' => self.parse_literal_string().map(Object::String),
            b'<' => {
                if self.peek_at(1) == Some(b'<') {
                    self.parse_dictionary(depth).map(Object::Dictionary)
                } else {
                    self.parse_hex_string().map(Object::String)
                }
            }
            b'[' => self.parse_array(depth).map(Object::Array),
            b'+' | b'-' | b'.' | b'0'..=b'9' => self.parse_number_or_reference(),
            _ => Err(Error::Syntax),
        }
    }
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Parsa l'oggetto indiretto che inizia esattamente a `offset`.
pub(crate) fn parse_indirect(
    data: &[u8],
    offset: usize,
    reference: Reference,
    limits: &Limits,
) -> Result<Object, Error> {
    if offset >= data.len() {
        return Err(Error::InvalidXref);
    }

    let mut cursor = Cursor::new(data, offset, limits);
    cursor.skip_whitespace()?;

    let object = cursor.parse_integer().map_err(|_| Error::InvalidXref)?;
    cursor.skip_whitespace()?;
    let generation = cursor.parse_integer().map_err(|_| Error::InvalidXref)?;
    if u32::try_from(object).ok() != Some(reference.object)
        || u16::try_from(generation).ok() != Some(reference.generation)
    {
        return Err(Error::InvalidXref);
    }

    cursor.skip_whitespace()?;
    cursor
        .expect_keyword(b"obj")
        .map_err(|_| Error::InvalidXref)?;

    let mut value = cursor.parse_object(0)?;

    cursor.skip_whitespace()?;
    if cursor.starts_with(b"stream") {
        let Object::Dictionary(dictionary) = value else {
            return Err(Error::Syntax);
        };
        value = Object::Stream(read_stream(&mut cursor, dictionary, limits)?);
    }

    cursor.skip_whitespace()?;
    cursor
        .expect_keyword(b"endobj")
        .map_err(|_| Error::InvalidXref)?;

    if cursor.position().saturating_sub(offset) > limits.max_object_size {
        return Err(Error::LimitExceeded);
    }

    Ok(value)
}

fn read_stream(
    cursor: &mut Cursor<'_>,
    dictionary: Dictionary,
    limits: &Limits,
) -> Result<Stream, Error> {
    cursor.expect_keyword(b"stream")?;
    match cursor.peek() {
        Some(b'\r') => {
            cursor.advance(1)?;
            if cursor.peek() == Some(b'\n') {
                cursor.advance(1)?;
            }
        }
        Some(b'\n') => cursor.advance(1)?,
        _ => return Err(Error::Syntax),
    }

    let length = match dictionary.get("Length") {
        Some(Object::Integer(value)) if *value >= 0 => {
            usize::try_from(*value).map_err(|_| Error::LimitExceeded)?
        }
        Some(Object::Reference(_)) => return Err(Error::Unsupported),
        _ => return Err(Error::Syntax),
    };
    if length > limits.max_object_size {
        return Err(Error::LimitExceeded);
    }

    let raw = cursor.take(length)?.to_vec();
    if cursor.peek() == Some(b'\r') {
        cursor.advance(1)?;
    }
    if cursor.peek() == Some(b'\n') {
        cursor.advance(1)?;
    }
    cursor.skip_whitespace()?;
    cursor.expect_keyword(b"endstream")?;

    let data = filters::decode(&dictionary, &raw, limits)?;
    Ok(Stream {
        dict: dictionary,
        raw,
        data,
    })
}

#[cfg(test)]
mod tests {
    use super::{is_delimiter, is_whitespace};
    use crate::limits::Limits;
    use crate::object::{Object, Reference};
    use crate::Error;

    #[test]
    fn whitespace_classification_matches_spec() {
        // Arrange
        let samples = [0x00_u8, 0x09, 0x0A, 0x0C, 0x0D, 0x20];

        // Act
        let classified = samples.iter().all(|byte| is_whitespace(*byte));

        // Assert
        assert!(classified);
        assert!(!is_whitespace(b'A'));
    }

    #[test]
    fn delimiter_classification_matches_spec() {
        // Arrange
        let samples = *b"()<>[]{}/%";

        // Act
        let classified = samples.iter().all(|byte| is_delimiter(*byte));

        // Assert
        assert!(classified);
        assert!(!is_delimiter(b'A'));
        assert!(!is_delimiter(b'#'));
    }

    fn parse_direct(input: &[u8]) -> Result<Object, Error> {
        let limits = Limits::default();
        let mut cursor = super::Cursor::new(input, 0, &limits);
        cursor.parse_object(0)
    }

    fn parse_direct_with(input: &[u8], limits: Limits) -> Result<Object, Error> {
        let mut cursor = super::Cursor::new(input, 0, &limits);
        cursor.parse_object(0)
    }

    #[test]
    fn parse_object_scalar_types_returns_typed_values() {
        // Arrange
        let cases: &[(&[u8], Object)] = &[
            (b"null", Object::Null),
            (b"true", Object::Bool(true)),
            (b"false", Object::Bool(false)),
            (b"42", Object::Integer(42)),
            (b"-7", Object::Integer(-7)),
            (
                b"/Name#41",
                Object::Name(crate::Name::new(alloc::string::String::from("NameA"))),
            ),
            (b"(ab\\n)", Object::String(b"ab\n".to_vec())),
            (b"<4142>", Object::String(b"AB".to_vec())),
        ];

        // Act
        let parsed: alloc::vec::Vec<_> = cases
            .iter()
            .map(|(input, _)| parse_direct(input).unwrap())
            .collect();

        // Assert
        for (index, (_, expected)) in cases.iter().enumerate() {
            assert_eq!(&parsed[index], expected);
        }
    }

    #[test]
    fn parse_reference_returns_reference() {
        // Arrange
        let input = b"12 0 R";

        // Act
        let parsed = parse_direct(input).unwrap();

        // Assert
        assert_eq!(parsed, Object::Reference(Reference::new(12, 0)));
    }

    #[test]
    fn parse_two_integers_without_r_returns_integer() {
        // Arrange
        let input = b"12 34";

        // Act
        let parsed = parse_direct(input).unwrap();

        // Assert
        assert_eq!(parsed, Object::Integer(12));
    }

    #[test]
    fn parse_nesting_beyond_limit_returns_limit_exceeded() {
        // Arrange
        let limits = Limits {
            max_nesting_depth: 2,
            ..Limits::default()
        };
        let input = b"[[[[1]]]]";
        let mut cursor = super::Cursor::new(input, 0, &limits);

        // Act
        let result = cursor.parse_object(0);

        // Assert
        assert_eq!(result, Err(Error::LimitExceeded));
    }

    #[test]
    fn parse_truncated_object_returns_error_without_panic() {
        // Arrange
        let inputs: &[&[u8]] = &[
            b"", b"n", b"nu", b"/Name#4", b"(", b"(abc", b"<4", b"<< /A 1", b"[1 2",
        ];

        // Act
        let results: alloc::vec::Vec<_> = inputs.iter().map(|input| parse_direct(input)).collect();

        // Assert
        assert!(results.iter().all(Result::is_err));
    }

    #[test]
    fn parse_name_beyond_budget_returns_limit_exceeded() {
        // Arrange
        let mut input: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
        input.push(b'/');
        input.extend(core::iter::repeat(b'A').take(12));
        let limits = Limits {
            max_object_size: 8,
            ..Limits::default()
        };

        // Act
        let result = parse_direct_with(&input, limits);

        // Assert
        assert_eq!(result, Err(Error::LimitExceeded));
    }

    #[test]
    fn parse_hex_string_beyond_budget_returns_limit_exceeded() {
        // Arrange
        let mut input: alloc::vec::Vec<u8> = alloc::vec::Vec::new();
        input.push(b'<');
        input.extend(core::iter::repeat(b'4').take(11));
        input.push(b'>');
        let limits = Limits {
            max_object_size: 8,
            ..Limits::default()
        };

        // Act
        let result = parse_direct_with(&input, limits);

        // Assert
        assert_eq!(result, Err(Error::LimitExceeded));
    }

    #[test]
    fn parse_name_at_budget_boundary_is_accepted() {
        // Arrange
        let input = b"/ABCDEFG";
        let limits = Limits {
            max_object_size: 8,
            ..Limits::default()
        };

        // Act
        let result = parse_direct_with(input, limits);

        // Assert
        assert!(matches!(result, Ok(Object::Name(_))));
    }

    #[test]
    fn parse_hex_string_at_budget_boundary_is_accepted() {
        // Arrange
        let input = b"<414243>";
        let limits = Limits {
            max_object_size: 8,
            ..Limits::default()
        };

        // Act
        let result = parse_direct_with(input, limits);

        // Assert
        assert_eq!(result, Ok(Object::String(b"ABC".to_vec())));
    }
}
