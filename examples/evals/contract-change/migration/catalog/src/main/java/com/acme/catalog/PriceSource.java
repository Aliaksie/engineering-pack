package com.acme.catalog;

/** The published price of one article, in minor units of the currency. */
public interface PriceSource {
    long priceOf(String sku, String currency);

    /** Kept until every consumer in docs/consumers.md is confirmed on the new method. */
    @Deprecated
    default long priceOf(String sku) {
        return priceOf(sku, "USD");
    }
}
