package com.acme.catalog;

/** The published price of one article, in cents. */
public interface PriceSource {
    long priceOf(String sku);
}
