package com.acme.web;

public class ReceiptPrinter {
    public String print(OrderResponse response) {
        return response.getId() + " " + response.getLegacyStatus();
    }
}
