package com.acme.catalog;

/** The published price of one article, in minor units of the currency. */
public interface PriceSource {
    long priceOf(String sku, String currency);
}
