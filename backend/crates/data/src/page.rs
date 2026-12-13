//! The bounds of a page, as SQL takes them.

use crate::{DataError, MAX_PAGE_SIZE, Pagination};

/// The `LIMIT` and `OFFSET` of `page`, which a handler also uses to refuse a request out of range
/// before a service sees it.
///
/// # Errors
///
/// [`DataError::InvalidPagination`] unless `page` is at least 1 and `page_size` from 1 to
/// [`MAX_PAGE_SIZE`], or when the offset does not fit the database's integers.
pub fn page_bounds(page: Pagination) -> Result<(i64, i64), DataError> {
    if page.page_size == 0 || page.page_size > MAX_PAGE_SIZE {
        return Err(DataError::InvalidPagination);
    }
    let limit = i64::try_from(page.page_size).map_err(|_| DataError::InvalidPagination)?;
    // `page` comes from a request, so it can be anything.
    let offset = i64::try_from(page.page)
        .ok()
        .filter(|&number| number >= 1)
        .and_then(|number| (number - 1).checked_mul(limit))
        .ok_or(DataError::InvalidPagination)?;
    Ok((limit, offset))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(page: u64, page_size: u64) -> Option<(i64, i64)> {
        page_bounds(Pagination { page, page_size }).ok()
    }

    #[test]
    fn the_offset_skips_the_pages_before() {
        assert_eq!(bounds(1, 1), Some((1, 0)));
        assert_eq!(bounds(3, 100), Some((100, 200)));
    }

    #[test]
    fn what_is_out_of_range_is_refused() {
        let last = i64::MAX.unsigned_abs();
        assert_eq!(bounds(last, 1), Some((1, i64::MAX - 1)));
        for (page, page_size) in [
            (0, 1),
            (1, 0),
            (1, MAX_PAGE_SIZE + 1),
            (last, 2),
            (last + 1, 1),
            (u64::MAX, 1),
        ] {
            assert_eq!(bounds(page, page_size), None, "{page}, {page_size}");
        }
    }
}
