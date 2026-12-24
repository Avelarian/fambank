//! Tests for the category domain core: `CategoryId`, `CategoryName`,
//! `CategoryType` and the `Category` aggregate.

use std::str::FromStr;

use fambank_backend::domain::category::{
    Category, CategoryId, CategoryIdParseError, CategoryName, CategoryNameError, CategoryType,
    CategoryTypeParseError, CATEGORY_NAME_MAX_LEN,
};

// ------------------------------------------------------------ category id ----

#[test]
fn category_id_roundtrips_through_display_and_from_str() {
    let id = CategoryId::new();
    let text = id.to_string();
    let parsed = CategoryId::from_str(&text).expect("a Display-ed CategoryId must parse back");
    assert_eq!(id, parsed);
}

#[test]
fn category_id_new_generates_unique_ids() {
    assert_ne!(CategoryId::new(), CategoryId::new());
}

#[test]
fn category_id_from_str_rejects_garbage() {
    assert_eq!(
        CategoryId::from_str("not-a-uuid").unwrap_err(),
        CategoryIdParseError
    );
}

// ---------------------------------------------------------- category name ----

#[test]
fn category_name_is_bounded_and_non_empty() {
    assert!(CategoryName::new("a".repeat(CATEGORY_NAME_MAX_LEN)).is_ok());
    assert_eq!(
        CategoryName::new("a".repeat(CATEGORY_NAME_MAX_LEN + 1)),
        Err(CategoryNameError::TooLong)
    );
    assert_eq!(CategoryName::new(""), Err(CategoryNameError::Empty));
    assert_eq!(CategoryName::new("   ").unwrap().as_str(), "   ");
    let name = CategoryName::new("Food").unwrap();
    assert_eq!(name.as_str(), "Food");
    assert_eq!(name.to_string(), "Food");
}

#[test]
fn category_name_from_str_roundtrip() {
    let name = CategoryName::new("Transport").unwrap();
    assert_eq!(CategoryName::from_str(name.as_str()).unwrap(), name);
    assert!(CategoryName::from_str("").is_err());
}

// ---------------------------------------------------------- category type ----

#[test]
fn category_type_roundtrips_through_display_and_from_str() {
    for (value, expected) in [
        (CategoryType::Income, "income"),
        (CategoryType::Expense, "expense"),
    ] {
        assert_eq!(value.as_str(), expected);
        assert_eq!(value.to_string(), expected);
        assert_eq!(CategoryType::from_str(expected).unwrap(), value);
    }
    assert_eq!(
        CategoryType::from_str("transfer").unwrap_err(),
        CategoryTypeParseError
    );
}

// ----------------------------------------------------------------- category ----

#[test]
fn category_create_builds_a_custom_category_with_fresh_id() {
    let category = Category::create(
        CategoryName::new("Gifts").unwrap(),
        CategoryType::Expense,
        1_700_000_000,
    );
    assert_eq!(category.name().as_str(), "Gifts");
    assert_eq!(category.category_type(), CategoryType::Expense);
    assert!(!category.is_predefined());
    assert_eq!(category.created_at(), 1_700_000_000);
    assert_ne!(category.id(), CategoryId::new());
}

#[test]
fn category_reconstitute_keeps_the_stored_id_and_predefined_flag() {
    let id = CategoryId::new();
    let category = Category::reconstitute(
        id,
        CategoryName::new("Salary").unwrap(),
        CategoryType::Income,
        true,
        0,
    );
    assert_eq!(category.id(), id);
    assert_eq!(category.name().as_str(), "Salary");
    assert_eq!(category.category_type(), CategoryType::Income);
    assert!(category.is_predefined());
    assert_eq!(category.created_at(), 0);
}

#[test]
fn renaming_a_category_keeps_everything_else() {
    let mut category = Category::create(
        CategoryName::new("Food").unwrap(),
        CategoryType::Expense,
        42,
    );
    let id = category.id();
    category.rename(CategoryName::new("Groceries").unwrap());
    assert_eq!(category.name().as_str(), "Groceries");
    assert_eq!(category.id(), id);
    assert_eq!(category.category_type(), CategoryType::Expense);
    assert!(!category.is_predefined());
    assert_eq!(category.created_at(), 42);
}

#[test]
fn category_is_comparable_and_debuggable() {
    let a = Category::reconstitute(
        CategoryId::new(),
        CategoryName::new("Health").unwrap(),
        CategoryType::Expense,
        true,
        0,
    );
    let b = a.clone();
    assert_eq!(a, b);
    let debug = format!("{a:?}");
    assert!(debug.contains("Health"));
}
