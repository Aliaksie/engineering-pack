package com.acme.promo;

/** Where a campaign's price label comes from. Not the catalog's price contract. */
public interface PriceSource {
    String priceOf(String campaign);
}
