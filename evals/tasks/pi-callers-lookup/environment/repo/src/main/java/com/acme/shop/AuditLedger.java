package com.acme.shop;

public class AuditLedger implements Ledger {
    @Override
    public void record(String sku) {
        System.out.println("audit " + sku);
    }
}
