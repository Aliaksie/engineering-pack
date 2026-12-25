package com.acme.promo;

public final class Banner {
    private final PriceSource labels;

    public Banner(PriceSource labels) {
        this.labels = labels;
    }

    public String text(String campaign) {
        return "Now " + labels.priceOf(campaign);
    }
}
